//! 直播间在不在播，从服务这一层看（施工 LV-64）：自己连上、没在播时 `status` 的那一句和 JSON 的 `air`、没交给 AI 的条数；
//! 开播以后是在播；下播 10 秒以后关了场景、字幕清空、自动连接照旧是开着（不是停住）；没在播时 `on --now` 是人手动开的，
//! `off` 以后停住；不带 `--now` 的 `on` 照在不在播算，回话里说没在播。对着假核心、假直播间、手拨的钟，自己连的那一步直接问（`tick`），不起每秒问一次的线程。

use std::sync::Mutex;
use std::sync::atomic::Ordering;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use live_event::Event;
use miyu_ext::{Core, Extension, FakeCore};
use serde_json::{Map, Value, json};

use super::{Service, method};
use crate::air::SETTLE_MS;
use crate::clock::ManualClock;
use crate::pump::tests::chat;
use crate::testdir::TempDir;
use crate::testing::{FakePassport, FakeRoom, FakeVault, Says, calls};

const WAITING: &str = "直播间：没在播，等开播。现在只连着直播间，AI 不说话，平常的语音对话照常；开播以后自动开始（没在播时没交给 AI 的弹幕和礼物 2 条）";

struct Rig {
    core: FakeCore,
    client: Core,
    service: std::sync::Arc<Service>,
    room: FakeRoom,
    clock: ManualClock,
    dir: TempDir,
}

/// 设置里有直播间 90001；假直播间每次连上都说没在播。
fn rig(name: &str) -> Rig {
    let dir = TempDir::new(name);
    crate::intro::record(Some(dir.path()), "s1", false);
    let room = FakeRoom::default();
    *room.says.lock().unwrap() = Says::NotLive;
    let clock = ManualClock::default();
    let service = Service::new(
        Some(dir.path()),
        std::sync::Arc::new(room.clone()),
        std::sync::Arc::new(FakePassport::default()),
        std::sync::Arc::new(FakeVault::default()),
        std::sync::Arc::new(clock.clone()),
        false,
    );
    let mut ext = Extension::new("t", "0");
    service.handlers(&mut ext);
    let (ready, client) = channel::<Core>();
    let ready = Mutex::new(ready);
    ext.ready(move |core| {
        let _ = ready.lock().unwrap().send(core.clone());
    });
    let mut config = Map::new();
    config.insert("live.room".into(), json!("90001"));
    let core = FakeCore::start(ext, config);
    let client = client.recv_timeout(Duration::from_secs(10)).unwrap();
    core.answer("venue.session", |_| {
        Ok(json!({"session": "s1", "created": false}))
    });
    core.answer("venue.plugins", |_| Ok(json!({})));
    core.answer("session.set_meta", |_| Ok(json!({})));
    crate::testing::plain_engine(&core);
    Rig {
        core,
        client,
        service,
        room,
        clock,
        dir,
    }
}

fn wait_for(label: &str, what: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !what() {
        assert!(Instant::now() < deadline, "waited 5 s for {label}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

impl Rig {
    fn status(&self) -> Value {
        method(&self.core, "status", json!({}))
    }

    /// 开、关场景：`true`、`false`，照先后。
    fn scenes(&self) -> Vec<bool> {
        calls(&self.core)
            .into_iter()
            .filter(|(name, params)| name == "bus.call" && params["method"] == "scene")
            .map(|(_, params)| params["params"]["on"] == true)
            .collect()
    }

    fn text(&self) -> Vec<String> {
        self.status()["text"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|line| line.as_str().map(str::to_string))
            .collect()
    }

    fn ai_subtitle(&self) -> String {
        std::fs::read_to_string(self.dir.path().join(crate::subtitles::AI_FILE)).unwrap_or_default()
    }
}

/// 自己连上、没在播：`status` 第二句是没在播、带没交给 AI 的条数，JSON 的 `air` 是 `waiting`、流量里有 `off_air`，`auto`
/// 照旧是 `on`；开播以后是在播。
#[test]
fn status_tells_waiting_and_then_live() {
    let rig = rig("svc-air-status");
    rig.service.tick(&rig.client);
    wait_for("waiting", || rig.status()["air"] == "waiting");
    rig.room.send(chat(1001, "样本观众甲", "主播好", false));
    rig.room.send(chat(1002, "样本观众乙", "在吗", false));
    wait_for("counted", || rig.status()["traffic"]["off_air"] == 2);
    let status = rig.status();
    assert_eq!(
        (status["on"].clone(), status["auto"].clone()),
        (json!(true), json!("on"))
    );
    let text = rig.text();
    assert_eq!(text[0], "直播开着：直播间 90001，会话 s1");
    assert_eq!(text[1], WAITING);
    assert!(rig.scenes().is_empty());
    rig.room.send(Event::LiveStart);
    wait_for("the scene", || rig.scenes() == [true]);
    wait_for("live", || rig.status()["air"] == "live");
    assert!(
        rig.text()[1].starts_with("直播间：在播，AI 在直播里说话（"),
        "{:?}",
        rig.text()
    );
    for language in ["en", "ja"] {
        let status = rig.core.request(
            "method.call",
            json!({"method": "status", "language": language, "params": {}}),
        );
        let line = status["text"][1].as_str().unwrap();
        assert!(line.contains('2') && !line.contains('{'), "{line}");
    }
}

/// 在播时下播：10 秒以后关了场景、字幕清空；连接还在，`auto` 是 `on`（不是停住），`status` 是没在播；后台日志一条开播、
/// 一条下播。
#[test]
fn a_live_end_closes_the_scene_clears_the_subtitles_and_keeps_the_link() {
    let rig = rig("svc-air-end");
    *rig.room.says.lock().unwrap() = Says::Live;
    rig.service.tick(&rig.client);
    wait_for("the scene", || rig.scenes() == [true]);
    method(
        &rig.core,
        "stage.event",
        json!({"events": [{"kind": "saying", "round": 1, "id": 3, "text": "欢迎来到直播间", "duration_ms": 1200, "at": 1}]}),
    );
    wait_for("the subtitle", || rig.ai_subtitle() == "欢迎来到直播间");
    rig.room.send(Event::LiveEnd);
    wait_for("heard", || {
        std::fs::read_to_string(rig.dir.path().join(crate::eventlog::FILE))
            .unwrap_or_default()
            .contains(r#""kind":"live""#)
    });
    rig.clock.advance(SETTLE_MS);
    wait_for("closed", || rig.scenes() == [true, false]);
    wait_for("cleared", || rig.ai_subtitle().is_empty());
    let status = rig.status();
    assert_eq!(
        (
            status["on"].clone(),
            status["auto"].clone(),
            status["air"].clone()
        ),
        (json!(true), json!("on"), json!("waiting"))
    );
    assert_eq!(rig.room.opened.lock().unwrap().len(), 1);
    rig.service.tick(&rig.client);
    assert_eq!(rig.room.opened.lock().unwrap().len(), 1, "still connected");
    let log = std::fs::read_to_string(rig.dir.path().join(crate::eventlog::FILE)).unwrap();
    let airs: Vec<Value> = log
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["kind"] == "air")
        .map(|line| line["on"].clone())
        .collect();
    assert_eq!(airs, [json!(true), json!(false)]);
}

/// 验收 4：没在播时 `miyu live on --now`：交了场景，`status` 是人手动开的；`off` 以后停住，场景关了。
#[test]
fn on_now_while_waiting_hands_over_by_hand() {
    let rig = rig("svc-air-forced");
    rig.service.tick(&rig.client);
    wait_for("waiting", || rig.status()["air"] == "waiting");
    let on = method(&rig.core, "on", json!({"now": true}));
    assert_eq!(on["room"], 90001, "{on}");
    assert_eq!(on["text"], json!(["直播开着：直播间 90001，会话 s1"]));
    assert_eq!(rig.scenes(), [true]);
    assert_eq!(rig.room.opened.lock().unwrap().len(), 1, "not reconnected");
    let status = rig.status();
    assert_eq!(status["air"], "forced");
    assert!(rig.text()[1].starts_with("直播间：用 miyu live on --now 手动开的"));
    let off = method(&rig.core, "off", json!({}));
    assert_eq!(off["off"], true);
    assert_eq!(rig.scenes(), [true, false]);
    assert_eq!(rig.status()["auto"], "paused");
}

const ON_WAITING: &str =
    "直播间现在没在播：只连着，开播以后自动开始。想不等开播马上开始，运行 miyu live on --now。";

/// 施工 LV-64 复核：没在播时不带 `--now` 的 `on` 不交场景，回话第二句说没在播、开播以后自动开始、想马上开用 `--now`；
/// 开播以后交。`off` 停住以后的 `on` 解除停住、重新连上，同样等开播（新连上的等读到在不在播再回话）。
#[test]
fn on_while_waiting_waits_for_the_stream() {
    let rig = rig("svc-air-on");
    rig.service.tick(&rig.client);
    wait_for("waiting", || rig.status()["air"] == "waiting");
    let on = method(&rig.core, "on", json!({}));
    assert_eq!(
        (on["room"].clone(), on["air"].clone()),
        (json!(90001), json!("waiting")),
        "{on}"
    );
    assert_eq!(
        on["text"],
        json!(["直播开着：直播间 90001，会话 s1", ON_WAITING])
    );
    std::thread::sleep(Duration::from_millis(700));
    assert!(rig.scenes().is_empty(), "{:?}", rig.scenes());
    assert_eq!(rig.status()["air"], "waiting");
    rig.room.send(Event::LiveStart);
    wait_for("the scene", || rig.scenes() == [true]);
    assert_eq!(rig.status()["air"], "live");
    method(&rig.core, "off", json!({}));
    assert_eq!(rig.status()["auto"], "paused");
    rig.service.keep.on_wait_ms.store(5_000, Ordering::SeqCst);
    let on = method(&rig.core, "on", json!({}));
    assert_eq!(on["text"][1], ON_WAITING, "{on}");
    assert_eq!(rig.room.opened.lock().unwrap().len(), 2);
    assert_eq!(rig.status()["auto"], "on");
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(rig.scenes(), [true, false]);
    for language in ["en", "ja"] {
        let on = rig.core.request(
            "method.call",
            json!({"method": "on", "language": language, "params": {}}),
        );
        let line = on["text"][1].as_str().unwrap();
        assert!(line.contains("--now") && !line.contains('{'), "{line}");
    }
}
