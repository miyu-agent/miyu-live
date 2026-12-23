//! 测试共用的假东西：假核心（开发包的 `FakeCore`）、假的直播间、假的平台登录。都不联网、不真的睡。

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use live_bili::Credentials;
use live_bili::login::{LoginError, PollStatus, QrLogin};
use live_event::{Connection, Event};
use miyu_ext::{Core, Extension, FakeCore};
use serde_json::{Map, Value, json};

use crate::login::{Passport, Vault};
use crate::source::{Opener, Source};

mod engine;
mod held;

pub use engine::FakeEngine;
pub use held::{HeldCore, Hold};

/// 一个假核心和连着它的 `Core`：`venue.session` 交 `s1`（新造的），`session.send` 交递增的序号（从 10 起），
/// `bus.call` 的 `scene` 交插件 `voice-assistant-silent` 和叫法 `小助手`、记下禁词的个数和 `plain_after_ms`，`status` 交回这两个
/// （照新的引擎，LV-14、LV-17；没交的数交回 `null`；不交 `speak_max_ms`，施工 LV-28 甲以后不看它），别的都回 `{}`。
pub fn rig() -> (FakeCore, Core) {
    rig_with(Map::new())
}

/// 同 [`rig`]，握手时交 `config`。
pub fn rig_with(config: Map<String, Value>) -> (FakeCore, Core) {
    let mut ext = Extension::new("t", "0");
    let (ready, client) = std::sync::mpsc::channel::<Core>();
    let ready = Mutex::new(ready);
    ext.ready(move |core| {
        let _ = ready.lock().unwrap().send(core.clone());
    });
    let core = FakeCore::start(ext, config);
    let client = client.recv_timeout(Duration::from_secs(10)).unwrap();
    core.answer("venue.session", |_| {
        Ok(json!({"session": "s1", "created": true}))
    });
    core.answer("session.note", |_| Ok(json!({"events": [1]})));
    core.answer("session.configure", |_| Ok(json!({})));
    core.answer("session.set_meta", |_| Ok(json!({})));
    core.answer("venue.plugins", |_| Ok(json!({})));
    let seq = AtomicU64::new(10);
    core.answer("session.send", move |_| {
        Ok(json!({"events": [seq.fetch_add(1, Ordering::SeqCst)]}))
    });
    // 引擎照约定记下禁词的个数（LV-14）和歇多久（LV-17），`status` 交回它们。
    let banned = Arc::new(AtomicU64::new(0));
    let rest = Arc::new(Mutex::new(Value::Null));
    core.answer("bus.call", move |params| match params["method"].as_str() {
        Some("scene") if params["params"]["on"] == true => {
            let count = params["params"]["banned"].as_array().map_or(0, Vec::len);
            banned.store(count as u64, Ordering::SeqCst);
            *rest.lock().unwrap() = params["params"]["plain_after_ms"].clone();
            Ok(json!({"plugins": ["voice-assistant-silent"], "names": ["小助手"]}))
        }
        Some("status") => Ok(json!({"banned": banned.load(Ordering::SeqCst),
                                     "plain_after_ms": rest.lock().unwrap().clone()})),
        _ => Ok(json!({})),
    });
    (core, client)
}

/// 给服务的测试用的假引擎：`scene` 交没有插件、没有叫法，记下 `plain_after_ms`，`status` 交回它（照 LV-17 以后的引擎；
/// 没交的交回 `null`；不交 `speak_max_ms`，施工 LV-28 甲以后不看它），别的都回同一个空的答复。
pub fn plain_engine(core: &FakeCore) {
    let rest = Arc::new(Mutex::new(Value::Null));
    core.answer("bus.call", move |params| match params["method"].as_str() {
        Some("scene") if params["params"]["on"] == true => {
            *rest.lock().unwrap() = params["params"]["plain_after_ms"].clone();
            Ok(json!({"plugins": [], "names": []}))
        }
        Some("status") => Ok(json!({"plain_after_ms": rest.lock().unwrap().clone()})),
        _ => Ok(json!({"plugins": [], "names": []})),
    });
}

/// 假核心收到的调用：方法名和参数，不算握手、登记那几样。
pub fn calls(core: &FakeCore) -> Vec<(String, Value)> {
    core.received()
        .into_iter()
        .filter_map(|line| {
            let method = line["method"].as_str()?.to_string();
            (!matches!(method.as_str(), "hello" | "provide" | "package.methods"))
                .then(|| (method, line["params"].clone()))
        })
        .collect()
}

/// 假的直播间：测试往 [`FakeRoom::send`] 里放事件；记下每次连的房间号、带没带凭据。
#[derive(Clone, Default)]
pub struct FakeRoom {
    /// 每次连：房间号、带没带凭据。
    pub opened: Arc<Mutex<Vec<(u64, bool)>>>,
    feeds: Arc<Mutex<Vec<Sender<Event>>>>,
    /// 下一次连失败。
    pub fail: Arc<Mutex<Option<String>>>,
    /// 每次连上先交什么（施工 LV-64）。
    pub says: Arc<Mutex<Says>>,
}

/// 假直播间每次连上先交什么（施工 LV-64）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Says {
    /// 什么都不先交。
    #[default]
    Nothing,
    /// 「连上了」，房间信息说在播。
    Live,
    /// 「连上了」，房间信息说没在播。
    NotLive,
    /// 「连上了」，读不到在不在播。
    Unknown,
}

impl FakeRoom {
    /// 给最近一次连上的那一个放一个事件。
    pub fn send(&self, event: Event) {
        if let Some(feed) = self.feeds.lock().unwrap().last() {
            let _ = feed.send(event);
        }
    }
}

struct FakeSource(Receiver<Event>);

impl Source for FakeSource {
    fn recv(&mut self, timeout: Duration) -> Option<Event> {
        self.0.recv_timeout(timeout).ok()
    }

    fn finished(&self) -> bool {
        false
    }
}

impl Opener for FakeRoom {
    fn open(&self, room: u64, credentials: Option<Credentials>) -> Result<Box<dyn Source>, String> {
        if let Some(why) = self.fail.lock().unwrap().take() {
            return Err(why);
        }
        self.opened
            .lock()
            .unwrap()
            .push((room, credentials.is_some()));
        let (sender, received) = channel();
        let says = *self.says.lock().unwrap();
        let live = match says {
            Says::Live => Some(true),
            Says::NotLive => Some(false),
            Says::Nothing | Says::Unknown => None,
        };
        if says != Says::Nothing {
            let connected = Connection::Connected {
                room_id: room,
                live,
            };
            let _ = sender.send(Event::Connection(connected));
        }
        self.feeds.lock().unwrap().push(sender);
        Ok(Box::new(FakeSource(received)))
    }
}

/// 一眼认得出是假的凭据。
pub fn fake_credentials() -> Credentials {
    Credentials::from_pairs(
        [
            ("SESSDATA", "FAKE-SESSDATA-0000"),
            ("bili_jct", "FAKE-JCT-0000"),
            ("DedeUserID", "42"),
        ],
        Some("FAKE-REFRESH-0000".to_string()),
    )
}

/// 假的平台登录：`poll` 照排好的交，`who` 只认 `valid` 那个编号的凭据（昵称「样本主播」）。
#[derive(Default)]
pub struct FakePassport {
    /// 排着的 `poll` 结果；没有了回「还没扫」。
    pub polls: Mutex<VecDeque<Result<PollStatus, LoginError>>>,
    /// `who` 认得的凭据的 `DedeUserID`；别的算失效。
    pub valid: Mutex<Option<u64>>,
    /// 取了几张二维码。
    pub started: Mutex<u32>,
}

impl Passport for FakePassport {
    fn start(&self) -> Result<QrLogin, LoginError> {
        let mut started = self.started.lock().unwrap();
        *started += 1;
        Ok(QrLogin {
            key: format!("key-{started}"),
            url: format!("https://example.invalid/qr/{started}"),
            png: vec![0x89, b'P', b'N', b'G', u8::try_from(*started).unwrap_or(0)],
        })
    }

    fn poll(&self, _key: &str) -> Result<PollStatus, LoginError> {
        self.polls
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Ok(PollStatus::Waiting))
    }

    fn who(&self, credentials: &Credentials) -> Result<Option<String>, LoginError> {
        let valid = *self.valid.lock().unwrap() == Some(credentials.user_id());
        Ok(valid.then(|| "样本主播".to_string()))
    }
}

/// 假的凭据存放：放在内存里。
#[derive(Default)]
pub struct FakeVault(pub Mutex<Option<Credentials>>);

impl Vault for FakeVault {
    fn load(&self) -> Option<Credentials> {
        self.0.lock().unwrap().clone()
    }

    fn save(&self, credentials: &Credentials) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(credentials.clone());
        Ok(())
    }

    fn delete(&self) -> Result<(), String> {
        *self.0.lock().unwrap() = None;
        Ok(())
    }
}
