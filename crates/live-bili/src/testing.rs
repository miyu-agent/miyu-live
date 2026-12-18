//! 测试用的假 HTTP、假时钟、假 WebSocket。测试一律不联网。

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::clock::{Clock, StopFlag};
use crate::http::{Http, HttpError, HttpResponse};
use crate::socket::{Connector, Recv, Socket, SocketError};

/// 正文是 JSON 的 200 响应。
pub(crate) fn ok_json(body: &serde_json::Value) -> HttpResponse {
    HttpResponse {
        status: 200,
        set_cookies: Vec::new(),
        body: body.to_string().into_bytes(),
    }
}

type Route = (String, VecDeque<Result<HttpResponse, HttpError>>);
/// 一次请求或者一次连接：（地址，请求头）。
pub(crate) type Call = (String, Vec<(String, String)>);
/// 每次连接发出去的帧。
pub(crate) type Sent = Arc<Mutex<Vec<Vec<Vec<u8>>>>>;

/// 按路径交回排好的响应；一条路径只剩最后一个响应时一直交它。记下每次请求。
#[derive(Default)]
pub(crate) struct FakeHttp {
    routes: Mutex<Vec<Route>>,
    pub calls: Mutex<Vec<Call>>,
}

impl FakeHttp {
    pub(crate) fn on(&self, path: &str, resp: Result<HttpResponse, HttpError>) {
        let mut r = self.routes.lock().unwrap();
        if let Some((_, q)) = r.iter_mut().find(|(p, _)| p == path) {
            q.push_back(resp);
        } else {
            r.push((path.to_string(), VecDeque::from([resp])));
        }
    }

    pub(crate) fn on_json(&self, path: &str, body: &serde_json::Value) {
        self.on(path, Ok(ok_json(body)));
    }

    /// 某条路径被调了几次。
    pub(crate) fn count(&self, path: &str) -> usize {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(u, _)| u.contains(path))
            .count()
    }
}

impl Http for FakeHttp {
    fn get(&self, url: &str, headers: &[(String, String)]) -> Result<HttpResponse, HttpError> {
        self.calls
            .lock()
            .unwrap()
            .push((url.to_string(), headers.to_vec()));
        let path = url.split('?').next().unwrap_or_default();
        let mut r = self.routes.lock().unwrap();
        let Some((_, q)) = r.iter_mut().find(|(p, _)| path.ends_with(p.as_str())) else {
            return Err(HttpError(format!("no fake route for {path}")));
        };
        if q.len() > 1 {
            q.pop_front().unwrap()
        } else {
            q.front().cloned().unwrap()
        }
    }
}

/// 假时钟：只有睡和收帧超时时往前走。
pub(crate) struct FakeClock {
    pub now: Mutex<Duration>,
    pub sleeps: Mutex<Vec<Duration>>,
}

impl FakeClock {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            now: Mutex::new(Duration::ZERO),
            sleeps: Mutex::new(Vec::new()),
        })
    }

    pub(crate) fn advance(&self, d: Duration) {
        *self.now.lock().unwrap() += d;
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Duration {
        *self.now.lock().unwrap()
    }

    fn unix_ms(&self) -> i64 {
        1_700_000_000_000 + i64::try_from(self.now().as_millis()).unwrap()
    }

    fn sleep(&self, d: Duration, stop: &StopFlag) -> bool {
        self.sleeps.lock().unwrap().push(d);
        self.advance(d);
        !stop.is_stopped()
    }
}

/// 假连接一步一步交出的东西。
#[derive(Debug, Clone)]
pub(crate) enum Step {
    Frame(Vec<u8>),
    /// 收帧超时，时钟往前走这么多。
    Wait(Duration),
    Closed,
    Error(&'static str),
}

/// 一次连接：连不上，或者连上以后按顺序交出这些步子。
pub(crate) type Script = Result<Vec<Step>, &'static str>;

/// 假 WebSocket：每次连接取下一个剧本；剧本用完就叫停，好让测试同步跑完。
pub(crate) struct FakeConnector {
    scripts: Mutex<VecDeque<Script>>,
    clock: Arc<FakeClock>,
    stop: StopFlag,
    /// 每次连接的（地址，请求头）。
    pub connects: Mutex<Vec<Call>>,
    /// 每次连接发出去的帧。
    pub sent: Sent,
}

impl FakeConnector {
    pub(crate) fn new(scripts: Vec<Script>, clock: Arc<FakeClock>, stop: StopFlag) -> Arc<Self> {
        Arc::new(Self {
            scripts: Mutex::new(scripts.into()),
            clock,
            stop,
            connects: Mutex::new(Vec::new()),
            sent: Arc::new(Mutex::new(Vec::new())),
        })
    }
}

impl Connector for FakeConnector {
    fn connect(
        &self,
        url: &str,
        headers: &[(String, String)],
    ) -> Result<Box<dyn Socket>, SocketError> {
        self.connects
            .lock()
            .unwrap()
            .push((url.to_string(), headers.to_vec()));
        let Some(script) = self.scripts.lock().unwrap().pop_front() else {
            self.stop.stop();
            return Err(SocketError("scripts used up".into()));
        };
        let steps = script.map_err(|e| SocketError(e.into()))?;
        let mut sent = self.sent.lock().unwrap();
        sent.push(Vec::new());
        Ok(Box::new(FakeSocket {
            steps: steps.into(),
            clock: self.clock.clone(),
            stop: self.stop.clone(),
            sent: self.sent.clone(),
            index: sent.len() - 1,
            last: self.scripts.lock().unwrap().is_empty(),
        }))
    }
}

struct FakeSocket {
    steps: VecDeque<Step>,
    clock: Arc<FakeClock>,
    stop: StopFlag,
    sent: Sent,
    index: usize,
    /// 最后一个剧本：步子用完就叫停，不再报断开。
    last: bool,
}

impl Socket for FakeSocket {
    fn send(&mut self, data: &[u8]) -> Result<(), SocketError> {
        self.sent.lock().unwrap()[self.index].push(data.to_vec());
        Ok(())
    }

    fn recv(&mut self) -> Result<Recv, SocketError> {
        match self.steps.pop_front() {
            Some(Step::Frame(f)) => Ok(Recv::Frame(f)),
            Some(Step::Wait(d)) => {
                self.clock.advance(d);
                Ok(Recv::Timeout)
            }
            Some(Step::Error(e)) => Err(SocketError(e.into())),
            None if self.last => {
                self.stop.stop();
                Ok(Recv::Timeout)
            }
            Some(Step::Closed) | None => Ok(Recv::Closed),
        }
    }

    fn close(&mut self) {}
}
