//! 测试用的假直播间（施工 LV-10 第三节己）：`MIYU_LIVE_TEST_FEED=<文件>` 时不连平台，照 `live-bili` 录音工具录下来的
//! `messages.jsonl`（或者同样格式的手写文件）里的时刻回放；`MIYU_LIVE_TEST_SPEED` 是加快的倍数（默认 1）。不发任何
//! 网络请求。
//!
//! 文件一行一条：`{"t": 收到的 Unix 毫秒, "op": 操作码, "body": 正文}`，只认操作码 5（业务报文），经 `live-bili` 的解析
//! 变成事件。录音里没有房间和主播的编号，所以文件可以在第一行写 `{"room_id": 真实房间号, "streamer": 主播的用户编号}`
//! （没有 `op`），不写的房间号用 `on` 给的、主播编号是 0（这时没有人被认成主播）。回放开始先交一个「连上了」；第一行
//! 还可以写 `"live": true` 或者 `false`（施工 LV-64），说连上时房间信息里在不在播，不写的是读不到（当成在播）。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use live_bili::{Connection, Credentials, Event, Parsed, RoomContext, parse_message};
use serde_json::Value;

use crate::source::{Opener, Source};

/// 环境变量：回放哪个文件。
pub const FEED_VAR: &str = "MIYU_LIVE_TEST_FEED";
/// 环境变量：加快几倍。
pub const SPEED_VAR: &str = "MIYU_LIVE_TEST_SPEED";
/// 回放的通道最多放几条（同 `live-bili` 的默认）。
const QUEUE: usize = 2_000;

/// 照文件回放。
#[derive(Debug, Clone)]
pub struct ReplayOpener {
    path: std::path::PathBuf,
    speed: f64,
}

impl ReplayOpener {
    /// 照环境变量：没设 `MIYU_LIVE_TEST_FEED` 的是 `None`；倍数不是正数的照 1。
    #[must_use]
    pub fn from_env() -> Option<ReplayOpener> {
        let path = std::env::var_os(FEED_VAR)?;
        let speed = std::env::var(SPEED_VAR)
            .ok()
            .and_then(|speed| speed.trim().parse::<f64>().ok())
            .filter(|speed| speed.is_finite() && *speed > 0.0)
            .unwrap_or(1.0);
        Some(ReplayOpener {
            path: path.into(),
            speed,
        })
    }
}

/// 读出来的：每个事件和它离第一条多少毫秒。
///
/// # Errors
///
/// 有一行不是 JSON：第几行。
pub fn parse(text: &str, room: u64) -> Result<Vec<(u64, Event)>, String> {
    let mut context = RoomContext {
        room_id: room,
        streamer: 0,
    };
    let mut first = None;
    let mut out = vec![(
        0,
        Event::Connection(Connection::Connected {
            room_id: room,
            live: None,
        }),
    )];
    for (n, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let value: Value =
            serde_json::from_str(line).map_err(|error| format!("line {}: {error}", n + 1))?;
        if value.get("op").is_none() {
            context.room_id = value["room_id"].as_u64().unwrap_or(context.room_id);
            context.streamer = value["streamer"].as_u64().unwrap_or(0);
            out[0].1 = Event::Connection(Connection::Connected {
                room_id: context.room_id,
                live: value["live"].as_bool(),
            });
            continue;
        }
        if value["op"] != 5 {
            continue;
        }
        let t = value["t"].as_u64().unwrap_or(0);
        let start = *first.get_or_insert(t);
        let body = serde_json::to_vec(&value["body"]).map_err(|error| error.to_string())?;
        if let (_, Parsed::Events(events)) = parse_message(&body, &context) {
            for event in events {
                out.push((t.saturating_sub(start), event));
            }
        }
    }
    Ok(out)
}

struct ReplaySource {
    events: Receiver<Event>,
    done: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl Source for ReplaySource {
    fn recv(&mut self, timeout: Duration) -> Option<Event> {
        self.events.recv_timeout(timeout).ok()
    }

    fn finished(&self) -> bool {
        self.done.load(Ordering::SeqCst)
    }
}

impl Drop for ReplaySource {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Opener for ReplayOpener {
    fn open(
        &self,
        room: u64,
        _credentials: Option<Credentials>,
    ) -> Result<Box<dyn Source>, String> {
        let text = std::fs::read_to_string(&self.path)
            .map_err(|error| format!("{}: {error}", self.path.display()))?;
        let events = parse(&text, room)?;
        let (sender, received) = sync_channel(QUEUE);
        let done = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let (finished, stopped, speed) = (Arc::clone(&done), Arc::clone(&stop), self.speed);
        std::thread::spawn(move || {
            play(&events, speed, &sender, &stopped);
            finished.store(true, Ordering::SeqCst);
        });
        Ok(Box::new(ReplaySource {
            events: received,
            done,
            stop,
        }))
    }
}

/// 照时刻一条条交出去；叫停的 50 毫秒以内回来。
fn play(events: &[(u64, Event)], speed: f64, sender: &SyncSender<Event>, stop: &AtomicBool) {
    let began = Instant::now();
    for (at, event) in events {
        #[allow(clippy::cast_precision_loss)]
        let due = Duration::from_secs_f64(*at as f64 / 1000.0 / speed);
        while began.elapsed() < due {
            if stop.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(
                due.saturating_sub(began.elapsed())
                    .min(Duration::from_millis(50)),
            );
        }
        if stop.load(Ordering::SeqCst) || sender.send(event.clone()).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests;
