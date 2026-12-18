//! 连接线程：走完取地址、连接、认证的流程，收报文，断了按退避重连。

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use serde_json::Value;

use crate::api::{ApiError, ApiSession, LIVE_WEB};
use crate::clock::{Clock, StopFlag, SystemClock};
use crate::event::{Connection, CountKind, Disconnect, Event};
use crate::http::{Cookies, Http, USER_AGENT, UreqHttp};
use crate::login::Credentials;
use crate::packet::{self, Limits, Tally};
use crate::parse::{self, Context, Parsed};
use crate::queue::EventQueue;
use crate::socket::{Connector, Recv, Socket, TungsteniteConnector};
use crate::stats::Stats;

const BACKOFF_MIN: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(30);

/// 录报文用的旁路：连接线程把原始的东西照原样交给它。
pub trait Tap: Send {
    /// 一个压缩包的原始字节（含包头）。
    fn compressed(&mut self, _raw: &[u8]) {}
    /// 一个解开以后的包：操作码和正文。
    fn packet(&mut self, _op: u32, _body: &[u8], _unix_ms: i64) {}
}

/// 连接的设置。
#[derive(Debug, Clone)]
pub struct Options {
    /// 房间号（短号、真号都行）。
    pub room: u64,
    /// 登录凭据；`None` 是匿名。
    pub credentials: Option<Credentials>,
    /// 事件通道最多放多少条。
    pub queue_capacity: usize,
    /// 包的上限。
    pub limits: Limits,
    /// 心跳间隔。
    pub heartbeat: Duration,
    /// 认证回复最多等多久。
    pub auth_timeout: Duration,
    /// 多久一点东西都没收到就算断了。
    pub idle_timeout: Duration,
}

impl Options {
    /// 默认设置：匿名，通道 2000 条，心跳 30 秒。
    #[must_use]
    pub fn new(room: u64) -> Self {
        Self {
            room,
            credentials: None,
            queue_capacity: 2000,
            limits: Limits::default(),
            heartbeat: Duration::from_secs(30),
            auth_timeout: Duration::from_secs(10),
            idle_timeout: Duration::from_secs(70),
        }
    }
}

/// 连接用到的几样外部的东西；测试里换成假的。
#[derive(Clone)]
pub struct Parts {
    /// HTTP。
    pub http: Arc<dyn Http>,
    /// WebSocket。
    pub connector: Arc<dyn Connector>,
    /// 时钟。
    pub clock: Arc<dyn Clock>,
}

impl Parts {
    /// 真的 HTTP、WebSocket 和时钟。
    #[must_use]
    pub fn real() -> Self {
        Self {
            http: Arc::new(UreqHttp::new()),
            connector: Arc::new(TungsteniteConnector::default()),
            clock: Arc::new(SystemClock::new()),
        }
    }
}

/// 一个直播间的连接。丢掉它就叫停并等线程结束。
pub struct Client {
    stop: StopFlag,
    queue: Arc<EventQueue>,
    stats: Arc<Mutex<Stats>>,
    thread: Option<JoinHandle<()>>,
}

fn lock(m: &Mutex<Stats>) -> MutexGuard<'_, Stats> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Client {
    /// 起连接线程。
    ///
    /// # Errors
    /// 起不了线程。
    pub fn start(
        options: Options,
        parts: Parts,
        tap: Option<Box<dyn Tap>>,
    ) -> std::io::Result<Self> {
        let stop = StopFlag::default();
        let queue = Arc::new(EventQueue::new(options.queue_capacity));
        let stats = Arc::new(Mutex::new(Stats::default()));
        let mut worker = Worker {
            options,
            parts,
            tap,
            stop: stop.clone(),
            queue: queue.clone(),
            stats: stats.clone(),
        };
        let thread = std::thread::Builder::new()
            .name("live-bili".into())
            .spawn(move || worker.run())?;
        Ok(Self {
            stop,
            queue,
            stats,
            thread: Some(thread),
        })
    }

    /// 取一个事件，最多等 `timeout`。线程结束并且取完了交回 `None`。
    #[must_use]
    pub fn recv(&self, timeout: Duration) -> Option<Event> {
        self.queue.pop(timeout)
    }

    /// 线程是不是已经结束（叫停以后）。
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.queue.is_closed()
    }

    /// 到现在的记数。
    #[must_use]
    pub fn stats(&self) -> Stats {
        let mut s = lock(&self.stats).clone();
        (s.events_dropped, s.kept_events_dropped) = self.queue.dropped();
        s
    }

    /// 叫停的开关，可以交给别的线程。
    #[must_use]
    pub fn stop_flag(&self) -> StopFlag {
        self.stop.clone()
    }

    /// 叫停并等线程结束。
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.stop();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// 下一次的等待：翻倍，最多 30 秒。
pub(crate) fn next_backoff(d: Duration) -> Duration {
    (d * 2).min(BACKOFF_MAX)
}

fn api_disconnect(e: ApiError) -> Disconnect {
    match e {
        ApiError::Network(m) => Disconnect::Network(m),
        ApiError::Status(code) => Disconnect::Api {
            code: i64::from(code),
            message: "http status".into(),
        },
        ApiError::Code {
            code: -101,
            message,
        } => Disconnect::AuthRejected(message),
        ApiError::Code { code, message } => Disconnect::Api { code, message },
        ApiError::Format(m) => Disconnect::Protocol(m),
    }
}

struct Worker {
    options: Options,
    parts: Parts,
    tap: Option<Box<dyn Tap>>,
    stop: StopFlag,
    queue: Arc<EventQueue>,
    stats: Arc<Mutex<Stats>>,
}

impl Worker {
    fn run(&mut self) {
        let mut cookies = Cookies::default();
        if let Some(c) = &self.options.credentials {
            cookies = c.cookies();
        }
        let mut api = ApiSession::new(self.parts.http.clone(), self.parts.clock.clone(), cookies);
        let mut backoff = BACKOFF_MIN;
        let mut attempt = 0usize;
        while !self.stop.is_stopped() {
            let reason = match self.session(&mut api, &mut backoff, attempt) {
                Ok(()) => break,
                Err(r) => r,
            };
            attempt += 1;
            lock(&self.stats).disconnects += 1;
            self.queue.push(Event::Connection(Connection::Disconnected {
                reason,
                retry_in_ms: u64::try_from(backoff.as_millis()).unwrap_or(u64::MAX),
            }));
            if !self.parts.clock.sleep(backoff, &self.stop) {
                break;
            }
            backoff = next_backoff(backoff);
        }
        self.queue.close();
    }

    /// 走一遍完整流程，一直收到断开。叫停交回 `Ok`，断开交回原因。
    fn session(
        &mut self,
        api: &mut ApiSession,
        backoff: &mut Duration,
        attempt: usize,
    ) -> Result<(), Disconnect> {
        api.ensure_buvid().map_err(api_disconnect)?;
        let room = api.room(self.options.room).map_err(api_disconnect)?;
        let server = api.danmu_server(room.id).map_err(api_disconnect)?;
        if self.stop.is_stopped() {
            return Ok(());
        }
        let (host, port) = &server.hosts[attempt % server.hosts.len()];
        let url = format!("wss://{host}:{port}/sub");
        let mut headers = vec![
            ("user-agent".to_string(), USER_AGENT.to_string()),
            ("origin".to_string(), LIVE_WEB.to_string()),
        ];
        if let Some(c) = api.cookies.header() {
            headers.push(("cookie".to_string(), c));
        }
        let mut sock = self
            .parts
            .connector
            .connect(&url, &headers)
            .map_err(|e| Disconnect::Network(e.0))?;
        let uid = self
            .options
            .credentials
            .as_ref()
            .map_or(0, Credentials::user_id);
        let auth = serde_json::json!({
            "uid": uid,
            "roomid": room.id,
            "protover": 3,
            "buvid": api.cookies.get("buvid3").unwrap_or_default(),
            "platform": "web",
            "type": 2,
            "key": server.token,
        });
        let ctx = Context {
            streamer: room.streamer,
            room_id: room.id,
        };
        let result = self.drive(sock.as_mut(), &auth.to_string(), &ctx, room.live, backoff);
        sock.close();
        result
    }

    fn drive(
        &mut self,
        sock: &mut dyn Socket,
        auth: &str,
        ctx: &Context,
        live: Option<bool>,
        backoff: &mut Duration,
    ) -> Result<(), Disconnect> {
        let clock = self.parts.clock.clone();
        let send = |sock: &mut dyn Socket, op, body: &[u8]| {
            sock.send(&packet::encode(op, packet::VER_CLIENT, body))
                .map_err(|e| Disconnect::Network(e.0))
        };
        send(sock, packet::OP_AUTH, auth.as_bytes())?;
        let mut authed = false;
        let start = clock.now();
        let mut last_rx = start;
        let mut next_beat = start;
        loop {
            if self.stop.is_stopped() {
                return Ok(());
            }
            let now = clock.now();
            if !authed && now.saturating_sub(start) >= self.options.auth_timeout {
                return Err(Disconnect::Network("no auth reply".into()));
            }
            if now.saturating_sub(last_rx) >= self.options.idle_timeout {
                return Err(Disconnect::Network("idle timeout".into()));
            }
            if authed && now >= next_beat {
                send(sock, packet::OP_HEARTBEAT, b"[object Object]")?;
                next_beat = now + self.options.heartbeat;
            }
            let frame = match sock.recv().map_err(|e| Disconnect::Network(e.0))? {
                Recv::Timeout => continue,
                Recv::Closed => return Err(Disconnect::Network("closed by server".into())),
                Recv::Frame(f) => f,
            };
            last_rx = clock.now();
            for p in self.decode(&frame) {
                match p.op {
                    packet::OP_AUTH_REPLY => {
                        auth_ok(&p.body)?;
                        if !authed {
                            authed = true;
                            *backoff = BACKOFF_MIN;
                            lock(&self.stats).connects += 1;
                            self.queue.push(Event::Connection(Connection::Connected {
                                room_id: ctx.room_id,
                                live,
                            }));
                        }
                    }
                    packet::OP_HEARTBEAT_REPLY => {
                        if let Some(value) = packet::heartbeat_value(&p.body) {
                            self.queue.push(Event::Count {
                                kind: CountKind::Heartbeat,
                                value,
                            });
                        }
                    }
                    packet::OP_MESSAGE => self.message(&p.body, ctx),
                    _ => {}
                }
            }
        }
    }

    fn decode(&mut self, frame: &[u8]) -> Vec<packet::Packet> {
        let mut tally = Tally::default();
        let tap = &mut self.tap;
        let packets = packet::decode_frame(frame, &self.options.limits, &mut tally, &mut |raw| {
            if let Some(t) = tap.as_mut() {
                t.compressed(raw);
            }
        });
        let mut s = lock(&self.stats);
        s.frames += 1;
        s.merge_tally(&tally);
        drop(s);
        if let Some(t) = self.tap.as_mut() {
            let ms = self.parts.clock.unix_ms();
            for p in &packets {
                t.packet(p.op, &p.body, ms);
            }
        }
        packets
    }

    fn message(&mut self, body: &[u8], ctx: &Context) {
        let parsed = serde_json::from_slice::<Value>(body).ok();
        let Some((cmd, v)) = parsed
            .as_ref()
            .and_then(|v| Some((parse::command_name(v)?, v)))
        else {
            lock(&self.stats).bad_json += 1;
            return;
        };
        let result = parse::parse(cmd, v, ctx);
        let mut s = lock(&self.stats);
        s.commands.add(cmd);
        match result {
            Parsed::Events(events) => {
                drop(s);
                for e in events {
                    self.queue.push(e);
                }
            }
            Parsed::Ignored => {}
            Parsed::Unknown => s.unknown.add(cmd),
            Parsed::Failed => s.failed.add(cmd),
        }
    }
}

/// 认证回复：`{"code":0}` 是成功，别的码是被拒。
fn auth_ok(body: &[u8]) -> Result<(), Disconnect> {
    let v: Value = serde_json::from_slice(body)
        .map_err(|_| Disconnect::Protocol("auth reply is not json".into()))?;
    match v.get("code").and_then(Value::as_i64) {
        Some(0) => Ok(()),
        Some(code) => Err(Disconnect::AuthRejected(format!("auth reply code {code}"))),
        None => Err(Disconnect::Protocol("auth reply has no code".into())),
    }
}

#[cfg(test)]
mod tests;
