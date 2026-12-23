//! 包开着、设置里有直播间号就自己连（施工 LV-40 甲），对着假核心、假直播间、手拨的钟：就绪以后不调 `on` 就开了；
//! 引擎没就绪时重试、`status` 说还没连上；推送换房间号、清空；`off` 停住、`on` 和推送解除；没有房间号什么都不调；
//! `off` 和卡在半路的自动开撞在一起；后台日志同一个原因不每次都记。
//!
//! 起自己开的线程用的是 `register` 交给 `Extension::ready` 的同一个函数（`keep_on`），只是等测试把假核心的回答都
//! 排好以后才起。线程每秒问一次用的是真的时间，重试的时刻看手拨的钟：钟不动它就什么都不做；测试拨了钟以后自己直接
//! 问一次（`tick`），不等那一秒。
//!
//! 施工 LV-64 以后自己连的只连着，平台说在播才由记行的那一头交场景：假直播间每次连上都说在播（`FakeRoom::says`），
//! 交场景、交不成以后排的重试都是在别的线程上发生的，测试等到看得见再核对（核对的东西没变）；每次重试都重新连了直播间。

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use miyu_ext::{Core, Extension, FakeCore};
use serde_json::{Map, Value, json};

use super::{Service, method};
use crate::clock::ManualClock;
use crate::scene::{Refused, TooMuch};
use crate::stage::OnError;
use crate::testdir::TempDir;
use crate::testing::{FakePassport, FakeRoom, FakeVault, Says, calls, fake_credentials};

const PAUSED: &str = "直播：停着（用 miyu live off 停的，miyu live on 恢复）";
const NO_ROOM: &str = "直播：关着（没有设置直播间号，在设置里填上就会自动连上）";
const KEPT: &str = "设置里的直播间号还在，运行 miyu live on 恢复。";

pub(super) struct Rig {
    pub(super) core: FakeCore,
    pub(super) service: Arc<Service>,
    /// 扩展这一头的 `Core`（`Extension::ready` 交来的）。
    pub(super) client: Core,
    pub(super) room: FakeRoom,
    pub(super) clock: ManualClock,
    dir: TempDir,
    pushes: Arc<AtomicUsize>,
}

/// 握手交 `config`；假核心照直播间号交会话 `s<房间号>`（找回的，补记一次说明），引擎照 `plain_engine`。还没起线程。
pub(super) fn rig(name: &str, config: &Value, offline: bool) -> Rig {
    let dir = TempDir::new(name);
    let room = FakeRoom::default();
    *room.says.lock().unwrap() = Says::Live;
    let passport = Arc::new(FakePassport::default());
    *passport.valid.lock().unwrap() = Some(42);
    let vault = Arc::new(FakeVault::default());
    *vault.0.lock().unwrap() = Some(fake_credentials());
    let clock = ManualClock::default();
    let service = Service::new(
        Some(dir.path()),
        Arc::new(room.clone()),
        passport,
        vault,
        Arc::new(clock.clone()),
        offline,
    );
    let mut ext = Extension::new("t", "0");
    service.handlers(&mut ext);
    let pushes = Arc::new(AtomicUsize::new(0));
    let handled = Arc::clone(&pushes);
    ext.on_config(move |_, _| {
        handled.fetch_add(1, Ordering::SeqCst);
    });
    let (ready, client) = channel::<Core>();
    let ready = Mutex::new(ready);
    ext.ready(move |core| {
        let _ = ready.lock().unwrap().send(core.clone());
    });
    let config: Map<String, Value> = config.as_object().cloned().unwrap_or_default();
    let core = FakeCore::start(ext, config);
    let client = client.recv_timeout(Duration::from_secs(10)).unwrap();
    core.answer("venue.session", |params| {
        let room = params["venue"]
            .as_str()
            .unwrap()
            .trim_start_matches("live:");
        Ok(json!({"session": format!("s{room}"), "created": false}))
    });
    core.answer("session.note", |_| Ok(json!({"events": [1]})));
    core.answer("venue.plugins", |_| Ok(json!({})));
    core.answer("session.set_meta", |_| Ok(json!({})));
    crate::testing::plain_engine(&core);
    Rig {
        core,
        service,
        client,
        room,
        clock,
        dir,
        pushes,
    }
}

impl Rig {
    /// 起自己开的线程：包就绪以后 `register` 起的那一个。
    pub(super) fn start(&self) {
        let service = Arc::clone(&self.service);
        let client = self.client.clone();
        std::thread::spawn(move || service.keep_on(&client));
    }

    /// 拨钟 `ms`，再问一次。
    fn advance(&self, ms: u64) {
        self.clock.advance(ms);
        self.service.tick(&self.client);
    }

    pub(super) fn status(&self) -> Value {
        method(&self.core, "status", json!({}))
    }

    /// 推一次改了的配置，等服务处理完（最多 5 秒）。
    pub(super) fn push(&self, keys: &Value) {
        let before = self.pushes.load(Ordering::SeqCst);
        self.core
            .notify("extension.config", json!({ "keys": keys }));
        wait_for("the push", || self.pushes.load(Ordering::SeqCst) > before);
    }

    /// 假核心收到的 `venue.session` 的场所，照先后。
    fn venues(&self) -> Vec<String> {
        calls(&self.core)
            .into_iter()
            .filter(|(method, _)| method == "venue.session")
            .map(|(_, params)| params["venue"].as_str().unwrap_or_default().to_string())
            .collect()
    }

    /// 交给引擎的开、关场景：开没开、场所。
    fn scenes(&self) -> Vec<(bool, String)> {
        calls(&self.core)
            .into_iter()
            .filter(|(method, params)| method == "bus.call" && params["method"] == "scene")
            .map(|(_, params)| {
                let scene = &params["params"];
                (
                    scene["on"] == true,
                    scene["venue"].as_str().unwrap_or_default().to_string(),
                )
            })
            .collect()
    }

    fn auto_logs(&self) -> Vec<Value> {
        std::fs::read_to_string(self.dir.path().join(crate::eventlog::FILE))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|line| line["kind"] == "auto")
            .collect()
    }
}

pub(super) fn wait_for(label: &str, what: impl Fn() -> bool) {
    let began = Instant::now();
    while !what() {
        assert!(
            began.elapsed() < Duration::from_secs(5),
            "waited 5 s: {label}"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// 等这一次交场景不成、关掉、排好了下一次（施工 LV-64：在记行的那一头的线程上发生）。排好以前 `status` 可能已经是
/// 关着的、还是上一次排的（到了时刻，还有 0 毫秒）。
fn failed_again(rig: &Rig) {
    wait_for("the try failed and the next one is set", || {
        let status = rig.status();
        status["on"] == false && status["retry_in_ms"].as_u64().is_some_and(|ms| ms > 0)
    });
}

fn first_line(status: &Value) -> String {
    status["text"][0].as_str().unwrap_or_default().to_string()
}

/// 引擎的 `scene`（开）头 `refusals` 次回没有就绪（`no_provider`），之后照 `plain_engine`。
fn engine_ready_after(core: &FakeCore, refusals: usize) {
    let tried = AtomicUsize::new(0);
    let rest = Mutex::new(Value::Null);
    core.answer("bus.call", move |params| match params["method"].as_str() {
        Some("scene") if params["params"]["on"] == true => {
            if tried.fetch_add(1, Ordering::SeqCst) < refusals {
                return Err(json!({"code": -32010, "message": "none",
                                  "data": {"reason": "no_provider"}}));
            }
            *rest.lock().unwrap() = params["params"]["plain_after_ms"].clone();
            Ok(json!({"plugins": [], "names": []}))
        }
        Some("status") => Ok(json!({"plain_after_ms": rest.lock().unwrap().clone()})),
        _ => Ok(json!({"plugins": [], "names": []})),
    });
}

/// 配置里有房间号：包就绪以后不调 `on` 就开了（造会话、交场景、连直播间，带存着的凭据）；`status` 是开着、`auto`
/// 是 `on`。测试用的回放（假直播间、不查登录）下也一样自己开，不带凭据。
#[test]
fn with_a_room_it_opens_once_ready_without_on() {
    for offline in [false, true] {
        let rig = rig(
            &format!("svc-auto-ready-{offline}"),
            &json!({"live.room": "90001"}),
            offline,
        );
        rig.start();
        wait_for("opened", || rig.room.opened.lock().unwrap().len() == 1);
        wait_for("handed over", || !rig.scenes().is_empty());
        assert_eq!(rig.venues(), ["live:90001"]);
        assert_eq!(rig.scenes(), [(true, "live:90001".to_string())]);
        assert_eq!(*rig.room.opened.lock().unwrap(), [(90001, !offline)]);
        let status = rig.status();
        assert_eq!(status["on"], true, "{status}");
        assert_eq!(status["auto"], "on");
        assert_eq!(status["session"], "s90001");
    }
}

/// 引擎头两次回没有就绪、第三次才成：3 秒、6 秒以后再试，开了；这当中 `status` 说还没连上、带那一句原因和秒数，
/// JSON 是 `retrying`、`retry_in_ms`、`why`。
#[test]
fn it_retries_until_the_engine_is_ready() {
    let rig = rig("svc-auto-retry", &json!({"live.room": "90001"}), false);
    engine_ready_after(&rig.core, 2);
    rig.start();
    wait_for("the first try", || rig.status()["why"].is_string());
    let status = rig.status();
    assert_eq!(status["on"], false, "{status}");
    assert_eq!(
        (status["retry_in_ms"].clone(), status["why"].clone()),
        (json!(3000), json!("no_engine"))
    );
    assert_eq!(
        first_line(&status),
        "直播：还没连上（对话引擎的包没有装或者没有就绪（总线上没有可用的 conversation）），3 秒后再试"
    );
    rig.advance(2_999);
    assert_eq!(rig.venues().len(), 1, "not yet");
    rig.advance(1);
    failed_again(&rig);
    let status = rig.status();
    assert_eq!(status["retry_in_ms"], 6000, "{status}");
    assert!(first_line(&status).ends_with("，6 秒后再试"), "{status}");
    assert_eq!(rig.venues().len(), 2);
    rig.advance(6_000);
    wait_for("handed over", || rig.scenes().iter().any(|(on, _)| *on));
    let status = rig.status();
    assert_eq!(status["on"], true, "{status}");
    assert_eq!(status["auto"], "on");
    assert_eq!(rig.venues().len(), 3);
    // 施工 LV-64：引擎没就绪是连上直播间、平台说在播以后交场景时才知道的，每一次都连了直播间。
    assert_eq!(*rig.room.opened.lock().unwrap(), [(90001, true); 3]);
    rig.advance(60_000);
    assert_eq!(rig.venues().len(), 3, "nothing more once on");
}

/// 直播包比引擎先起来（软件包更新时就是这样，施工 LV-66）：引擎的程序还没连上核心，向它要叫法回 `program_not_running`；
/// 3 秒以后再试就连上了，不是 30 秒。
#[test]
fn an_engine_program_still_starting_is_tried_again_in_3_seconds() {
    let rig = rig("svc-auto-starting", &json!({"live.room": "90001"}), false);
    rig.core.answer("bus.call", |_| {
        Err(json!({"code": -32010, "message": "Program not running.",
                   "data": {"reason": "program_not_running"}}))
    });
    rig.start();
    wait_for("the first try", || rig.status()["why"].is_string());
    let status = rig.status();
    assert_eq!(
        (status["retry_in_ms"].clone(), status["why"].clone()),
        (json!(3000), json!("no_engine")),
        "{status}"
    );
    crate::testing::plain_engine(&rig.core);
    rig.advance(3_000);
    wait_for("handed over", || rig.scenes().len() == 1);
    assert_eq!(rig.status()["on"], true);
}

/// 推送把房间号改成另一个：关了旧的、开了新的；推送清空（`null`）：关了，时间往后走也不开；填上：马上开；空字符串：关了。
#[test]
fn a_pushed_room_switches_and_a_cleared_room_closes() {
    let rig = rig("svc-auto-push", &json!({"live.room": "90001"}), false);
    rig.start();
    wait_for("opened", || rig.status()["on"] == true);
    wait_for("handed over", || rig.scenes().len() == 1);
    rig.push(&json!({"live.room": "90002"}));
    wait_for("handed over again", || rig.scenes().len() == 3);
    let status = rig.status();
    assert_eq!(
        (status["on"].clone(), status["room"].clone()),
        (json!(true), json!(90002))
    );
    assert_eq!(
        rig.scenes(),
        [
            (true, "live:90001".to_string()),
            (false, "live:90001".to_string()),
            (true, "live:90002".to_string())
        ]
    );
    rig.push(&json!({"live.room": null}));
    let status = rig.status();
    assert_eq!(status["on"], false, "{status}");
    assert_eq!(status["auto"], "no_room");
    assert_eq!(first_line(&status), NO_ROOM);
    assert_eq!(
        rig.scenes().last(),
        Some(&(false, "live:90002".to_string()))
    );
    rig.advance(120_000);
    assert_eq!(rig.venues().len(), 2, "no room, no retry");
    rig.push(&json!({"live.room": "90003"}));
    assert_eq!(rig.status()["room"], 90003);
    rig.push(&json!({"live.room": ""}));
    let status = rig.status();
    assert_eq!(
        (status["on"].clone(), status["auto"].clone()),
        (json!(false), json!("no_room"))
    );
    assert_eq!(rig.venues(), ["live:90001", "live:90002", "live:90003"]);
}

/// `off` 以后时间往后走不再开，`status` 说停着；回话后面说房间号还在；`on` 以后开；再 `off`，推送改了房间号又开。
#[test]
fn off_pauses_until_on_or_a_changed_room() {
    let rig = rig("svc-auto-off", &json!({"live.room": "90001"}), false);
    rig.start();
    wait_for("opened", || rig.status()["on"] == true);
    let off = method(&rig.core, "off", json!({}));
    assert_eq!(off["off"], true, "{off}");
    assert_eq!(
        off["text"],
        json!(["直播关了：直播间 90001（会话留着）", KEPT])
    );
    for _ in 0..5 {
        rig.advance(60_000);
    }
    let status = rig.status();
    assert_eq!(
        (status["on"].clone(), status["auto"].clone()),
        (json!(false), json!("paused"))
    );
    assert_eq!(first_line(&status), PAUSED);
    assert_eq!(rig.venues().len(), 1);
    let on = method(&rig.core, "on", json!({}));
    assert_eq!(on["room"], 90001, "{on}");
    assert_eq!(rig.venues().len(), 2);
    rig.advance(60_000);
    assert_eq!(rig.status()["auto"], "on");
    method(&rig.core, "off", json!({}));
    rig.advance(60_000);
    assert_eq!(rig.status()["on"], false);
    rig.push(&json!({"live.room": "90002"}));
    let status = rig.status();
    assert_eq!(
        (status["on"].clone(), status["room"].clone()),
        (json!(true), json!(90002))
    );
}

/// 配置里没有房间号：就绪以后、时间往后走都什么都不调；`status` 是没有房间号的那一句；`off` 的回话不加那一句。
#[test]
fn without_a_room_nothing_is_called() {
    let rig = rig("svc-auto-no-room", &json!({}), false);
    rig.start();
    for _ in 0..3 {
        rig.advance(30_000);
    }
    let status = rig.status();
    assert_eq!(
        (status["on"].clone(), status["auto"].clone()),
        (json!(false), json!("no_room"))
    );
    assert_eq!(first_line(&status), NO_ROOM);
    let off = method(&rig.core, "off", json!({}));
    assert_eq!(off["text"], json!(["直播本来就关着。"]), "{off}");
    let touched = calls(&rig.core);
    assert!(touched.is_empty(), "{touched:?}");
    assert!(rig.room.opened.lock().unwrap().is_empty());
}

/// `off` 和自动开撞在一起：自动开已经决定要开、卡在 `venue.session` 上（假核心扣着回答）时调 `off`。`off` 等它开完，
/// 把刚开的关掉；最后是关着、停住，时间往后走也不再开。
#[test]
fn off_during_a_halfway_auto_open_ends_off_and_paused() {
    let rig = rig("svc-auto-race", &json!({"live.room": "90001"}), false);
    // 施工 LV-64：这里看的是 `off` 和卡在半路的「连上」撞在一起，假直播间不说在不在播，场景不交，`off` 只断开。
    *rig.room.says.lock().unwrap() = Says::Nothing;
    let entered = Arc::new(AtomicBool::new(false));
    let (release, held) = channel::<()>();
    let held: Mutex<Option<Receiver<()>>> = Mutex::new(Some(held));
    let seen = Arc::clone(&entered);
    rig.core.answer("venue.session", move |_| {
        if let Some(held) = held.lock().unwrap().take() {
            seen.store(true, Ordering::SeqCst);
            let _ = held.recv_timeout(Duration::from_secs(5));
        }
        Ok(json!({"session": "s90001", "created": false}))
    });
    rig.start();
    wait_for("the auto open is halfway", || {
        entered.load(Ordering::SeqCst)
    });
    let off = std::thread::scope(|scope| {
        let off = scope.spawn(|| method(&rig.core, "off", json!({})));
        wait_for("off has paused", || rig.service.keep.paused());
        assert!(!off.is_finished(), "off waits for the open in flight");
        release.send(()).unwrap();
        off.join().unwrap()
    });
    assert_eq!(off["off"], true, "{off}");
    assert!(rig.scenes().is_empty(), "{:?}", rig.scenes());
    assert!(rig.service.stage.snapshot().is_none());
    for _ in 0..5 {
        rig.advance(60_000);
    }
    let status = rig.status();
    assert_eq!(
        (status["on"].clone(), status["auto"].clone()),
        (json!(false), json!("paused"))
    );
    assert_eq!(rig.venues().len(), 1);
    assert_eq!(rig.room.opened.lock().unwrap().len(), 1);
}

/// 后台日志：引擎一直没就绪，同一个原因只在头一次和每满 5 分钟记一条 `auto`（原因码、多久以后再试）。
#[test]
fn the_same_reason_is_not_logged_every_time() {
    let rig = rig("svc-auto-log", &json!({"live.room": "90001"}), false);
    engine_ready_after(&rig.core, usize::MAX);
    rig.start();
    wait_for("the first try", || rig.status()["why"].is_string());
    let mut elapsed = 0;
    while elapsed < 300_000 {
        let wait = rig.status()["retry_in_ms"].as_u64().unwrap();
        elapsed += wait;
        rig.advance(wait);
        failed_again(&rig);
    }
    let tries = rig.venues().len();
    assert_eq!(
        tries, 14,
        "0, 3, 9, 21, 45 s and then every 30 s up to 315 s"
    );
    // 记日志在排好下一次以后（`settle`），等它写完再看。
    wait_for("the second log", || rig.auto_logs().len() >= 2);
    let logs = rig.auto_logs();
    assert_eq!(logs.len(), 2, "{logs:?}");
    assert_eq!(
        (logs[0]["why"].clone(), logs[0]["retry_in_ms"].clone()),
        (json!("no_engine"), json!(3000))
    );
    assert_eq!(logs[1]["retry_in_ms"], 30000);
}

/// 原因码和 `on` 回的错误码是同一套（`service::refusal`）；只有对话引擎没就绪、正忙算「过一会儿多半就好」。
#[test]
fn the_codes_match_the_on_errors() {
    let all = [
        OnError::Refused(Refused::NoEngine),
        OnError::Refused(Refused::Busy),
        OnError::Refused(Refused::TooOldForBanned),
        OnError::Refused(Refused::TooOldForRest),
        OnError::Refused(Refused::Core {
            method: "venue.session".into(),
            code: "x".into(),
            message: "y".into(),
        }),
        OnError::Banned(TooMuch::Words(3000)),
        OnError::Banned(TooMuch::Long(1)),
        OnError::Connect("x".into()),
        OnError::Judge(crate::judge::LoadError::Params(Vec::new())),
    ];
    for why in &all {
        let (code, soon) = crate::auto::classify(why).unwrap();
        let error = crate::service::refusal("zh", why);
        assert_eq!(error.code.as_deref(), Some(code), "{why:?}");
        assert_eq!(
            soon,
            matches!(why, OnError::Refused(Refused::NoEngine | Refused::Busy)),
            "{why:?}"
        );
    }
    assert_eq!(crate::auto::classify(&OnError::NoRoom), None);
}
