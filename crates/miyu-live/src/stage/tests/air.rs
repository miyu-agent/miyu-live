//! 直播间在不在播（施工 LV-64 验收第 1～7 条）：自己连（`Stage::connect`）的只连着，平台说在播、读不到的才交场景；
//! 没在播时来的不记进会话、不问判官、不交给引擎，只记数；交着的时候下播，10 秒以后关场景、连接留着，排着的丢掉记数，
//! 10 秒里又开播的不关；人手动开的（`Stage::on`）不管在不在播都交着；重连照新读到的；交不成的关掉、叫钩子。
//! 对着能扣住回答的假核心（判官的回答扣着，看「排着等判的」）、手拨的钟。

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use live_event::{Connection, Disconnect, Event};
use miyu_ext::{Core, Extension};
use serde_json::{Map, Value, json};

use super::{FakeRoom, OnError, Refused, Settings, Stage, all};
use crate::air::{SETTLE_MS, View};
use crate::clock::ManualClock;
use crate::eventlog::EventLog;
use crate::pump::tests::{chat, gift};
use crate::testdir::TempDir;
use crate::testing::{HeldCore, Hold, Says};

const YES: &str = r#"{"relevance": 7, "willingness": 7, "social": 7, "timing": 7, "continuity": 7, "should_reply": true}"#;

pub(super) struct Rig {
    pub(super) core: HeldCore,
    pub(super) client: Core,
    pub(super) stage: Stage,
    pub(super) room: FakeRoom,
    pub(super) clock: ManualClock,
    pub(super) dir: TempDir,
    /// 判官的回答扣在 `judge` 这个键上，放开以前排着等判。
    hold: Arc<Hold>,
    /// 这几个会话已经删了：`session.configure` 回 `session_not_found`。
    gone: Arc<Mutex<HashSet<String>>>,
}

/// 假直播间每次连上先说 `says`；`venue.session` 依次交 `s1`、`s2`……；引擎的 `status` 带叫法。
pub(super) fn rig(name: &str, says: Says) -> Rig {
    let (core, client) = HeldCore::start(Extension::new("t", "0"), &Map::new());
    let opened = std::sync::atomic::AtomicU64::new(0);
    core.answer("venue.session", move |_| {
        let n = opened.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        Ok(json!({"session": format!("s{n}"), "created": true}))
    });
    core.answer("session.note", |_| Ok(json!({"events": [1]})));
    core.answer("session.set_meta", |_| Ok(json!({})));
    core.answer("venue.plugins", |_| Ok(json!({})));
    let seq = std::sync::atomic::AtomicU64::new(10);
    core.answer("session.send", move |_| {
        Ok(json!({"events": [seq.fetch_add(1, std::sync::atomic::Ordering::SeqCst)]}))
    });
    let gone: Arc<Mutex<HashSet<String>>> = Arc::default();
    let deleted = Arc::clone(&gone);
    core.answer("session.configure", move |params| {
        let session = params["session"].as_str().unwrap_or_default();
        if deleted.lock().unwrap().contains(session) {
            return Err(
                json!({"code": -32010, "message": "no", "data": {"reason": "session_not_found"}}),
            );
        }
        Ok(json!({}))
    });
    core.answer("bus.call", |params| match params["method"].as_str() {
        Some("status") => Ok(json!({"plain_after_ms": 0, "names": ["小助手"]})),
        _ => Ok(json!({"plugins": [], "names": ["小助手"]})),
    });
    core.answer("venue.records", |params| {
        Ok(json!({"records": "", "current": format!("[c] row {}", params["msg"])}))
    });
    core.answer("persona.read", |_| Ok(json!({"text": ""})));
    let hold = Arc::new(Hold::default());
    let gate = Arc::clone(&hold);
    core.answer("model.call", move |_| {
        gate.wait("judge", Duration::from_secs(8));
        Ok(json!({"text": YES, "provider": "p", "model": "m"}))
    });
    let dir = TempDir::new(name);
    let room = FakeRoom::default();
    *room.says.lock().unwrap() = says;
    let clock = ManualClock::default();
    let stage = Stage::new(
        Arc::new(room.clone()),
        Arc::new(EventLog::new(Some(dir.path()))),
        Arc::new(clock.clone()),
    );
    Rig {
        core,
        client,
        stage,
        room,
        clock,
        dir,
        hold,
        gone,
    }
}

pub(super) fn wait_for(label: &str, what: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !what() {
        assert!(Instant::now() < deadline, "waited 5 s for {label}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// 让记行的那一头转上几圈（它没事的时候 500 毫秒看一次）。
pub(super) fn settle() {
    std::thread::sleep(Duration::from_millis(700));
}

impl Rig {
    /// 调用写成「方法」或者「bus.call:短名」，开、关场景写成「scene:true」「scene:false」。
    pub(super) fn steps(&self) -> Vec<String> {
        self.core
            .calls()
            .into_iter()
            .map(|(method, params)| match params["method"].as_str() {
                Some("scene") => format!("scene:{}", params["params"]["on"]),
                Some(short) => format!("{method}:{short}"),
                None => method,
            })
            .collect()
    }

    pub(super) fn count(&self, step: &str) -> usize {
        self.steps().iter().filter(|s| *s == step).count()
    }

    pub(super) fn air(&self) -> View {
        self.stage.snapshot().unwrap().air
    }

    pub(super) fn off_air(&self) -> u64 {
        self.stage.snapshot().unwrap().watch.off_air
    }

    pub(super) fn logged(&self, kind: &str) -> Vec<Value> {
        std::fs::read_to_string(self.dir.path().join(crate::eventlog::FILE))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|line| line["kind"] == kind)
            .collect()
    }

    pub(super) fn connect(&self, settings: &Settings) {
        self.stage
            .connect(&self.client, Some(90001), settings, None)
            .unwrap();
    }
}

fn connected(live: Option<bool>) -> Event {
    Event::Connection(Connection::Connected {
        room_id: 90001,
        live,
    })
}

/// 验收 1：连上时读到没在播：不开场景；弹幕、礼物、主播的弹幕都不记进会话、不问判官、不交给引擎，只记数（连接交来的
/// 照数，不进筛子）；`status` 是没在播。自己连的向引擎要了叫法（`status`），没开场景。
#[test]
fn not_live_at_connect_hands_nothing_over() {
    let rig = rig("air-not-live", Says::NotLive);
    rig.connect(&Settings::default());
    wait_for("waiting", || rig.air() == View::Waiting);
    rig.room.send(chat(1001, "样本观众甲", "主播好", false));
    rig.room.send(chat(1002, "样本观众乙", "小助手在吗", false));
    rig.room.send(gift(1003, "样本观众丙", 50));
    rig.room.send(chat(2001, "样本主播", "还没开播", true));
    wait_for("counted", || rig.off_air() == 4);
    settle();
    let steps = rig.steps();
    assert_eq!(
        steps,
        [
            "venue.session",
            "session.note",
            "session.configure",
            "session.configure",
            "session.set_meta",
            "bus.call:status"
        ],
        "{steps:?}"
    );
    let now = rig.stage.snapshot().unwrap();
    assert_eq!((now.watch.incoming.chats, now.watch.incoming.gifts), (3, 1));
    assert_eq!(now.watch.sieve.chats, 0, "nothing went into the sieve");
    assert_eq!(now.tally.written, 0);
    assert!(rig.logged("air").is_empty());
    // `off` 不关没交的场景。
    rig.stage.off(&rig.client);
    assert_eq!(rig.count("scene:false"), 0);
}

/// 验收 2：之后来开播：交了场景（带叫法的引擎），之后的弹幕照常记、照常交；后台日志记了一条开播。
#[test]
fn a_live_start_hands_over_and_the_lines_flow() {
    let rig = rig("air-start", Says::NotLive);
    rig.connect(&all());
    wait_for("waiting", || rig.air() == View::Waiting);
    rig.room.send(Event::LiveStart);
    // 交场景的最后一步是报插件。
    wait_for("the plugins", || rig.count("venue.plugins") == 1);
    assert_eq!(rig.count("scene:true"), 1);
    assert_eq!(rig.air(), View::Live);
    rig.room.send(chat(1001, "样本观众甲", "主播好", false));
    // 假核心收到 `write` 的时候记行的那一头还没记数：等记数。
    wait_for("the write", || {
        rig.stage.snapshot().unwrap().tally.written == 1
    });
    assert_eq!(rig.count("bus.call:write"), 1);
    assert_eq!(rig.count("session.send"), 1);
    assert_eq!(rig.off_air(), 0);
    let logs = rig.logged("air");
    assert_eq!(logs.len(), 1, "{logs:?}");
    assert_eq!(
        (logs[0]["on"].clone(), logs[0]["air"].clone()),
        (json!(true), json!("live"))
    );
    rig.stage.off(&rig.client);
    assert_eq!(rig.count("scene:false"), 1);
}

/// 验收 3：在播时下播：10 秒以内不关、弹幕照收，到 10 秒关了场景；连接没断（还开着、只连了一次）；排着等判的丢了、记进
/// `stale`，判官回来以后不交；之后来的弹幕不进会话、记数；后台日志记了一条下播、一条丢了几条。
#[test]
fn a_live_end_closes_after_ten_seconds_and_drops_the_waiting() {
    let rig = rig("air-end", Says::Live);
    rig.connect(&Settings::default());
    wait_for("the scene", || rig.count("scene:true") == 1);
    rig.room.send(chat(1001, "样本观众甲", "今天播什么", false));
    rig.room.send(chat(1002, "样本观众乙", "晚上好呀", false));
    wait_for("both asked", || rig.hold.inside() == 2);
    rig.room.send(Event::LiveEnd);
    wait_for("heard", || rig.logged("live").len() == 1);
    rig.clock.advance(SETTLE_MS - 1);
    rig.room
        .send(chat(2001, "样本主播", "下播前最后一句", true));
    wait_for("still taken", || rig.count("bus.call:write") == 1);
    settle();
    assert_eq!(rig.count("scene:false"), 0, "not before ten seconds");
    rig.clock.advance(1);
    wait_for("closed", || rig.count("scene:false") == 1);
    // 关了场景以后记行的那一头才丢排着的、记一条 `off_air`。
    wait_for("dropped", || !rig.logged("off_air").is_empty());
    let now = rig.stage.snapshot().unwrap();
    assert_eq!(now.tally.stale, 2);
    assert_eq!(now.air, View::Waiting);
    assert_eq!(rig.room.opened.lock().unwrap().len(), 1, "the link stays");
    rig.hold.release_all();
    rig.room.send(chat(1003, "样本观众丙", "下播了吗", false));
    wait_for("counted", || rig.off_air() == 1);
    settle();
    assert_eq!(
        rig.count("bus.call:write"),
        1,
        "the judged ones are not told"
    );
    assert_eq!(rig.count("session.send"), 3);
    let logs = rig.logged("air");
    let ons: Vec<Value> = logs.iter().map(|log| log["on"].clone()).collect();
    assert_eq!(ons, [json!(true), json!(false)], "{logs:?}");
    assert_eq!(rig.logged("off_air")[0]["dropped"], 2);
    rig.stage.off(&rig.client);
    assert_eq!(rig.count("scene:false"), 1, "off does not close it again");
}

/// 验收 3 的后半：下播以后 10 秒里又开播的，场景没有关过。
#[test]
fn a_live_start_within_ten_seconds_keeps_the_scene() {
    let rig = rig("air-flap", Says::Live);
    rig.connect(&all());
    wait_for("the scene", || rig.count("scene:true") == 1);
    rig.room.send(Event::LiveEnd);
    wait_for("heard", || rig.logged("live").len() == 1);
    rig.clock.advance(SETTLE_MS - 1);
    rig.room.send(Event::LiveStart);
    wait_for("heard again", || rig.logged("live").len() == 2);
    rig.clock.advance(100 * SETTLE_MS);
    settle();
    assert_eq!(rig.count("scene:false"), 0);
    assert_eq!(rig.count("scene:true"), 1);
    assert_eq!(rig.air(), View::Live);
}

/// 下播正好在交场景的那一瞬间到（报插件的那一步还没回来，施工 LV-80 补）：照样等 10 秒，没有当场关；10 秒里又开播的场景没有
/// 关过，没再开播的到点才关。
#[test]
fn a_live_end_during_the_hand_over_still_waits_ten_seconds() {
    for back in [true, false] {
        let rig = rig(&format!("air-end-while-handing-{back}"), Says::Live);
        let plugins = Arc::new(Hold::default());
        let gate = Arc::clone(&plugins);
        rig.core.answer("venue.plugins", move |_| {
            gate.wait("plugins", Duration::from_secs(8));
            Ok(json!({}))
        });
        rig.connect(&all());
        plugins.wait_inside(1, Duration::from_secs(5));
        rig.room.send(Event::LiveEnd);
        wait_for("heard", || rig.logged("live").len() == 1);
        plugins.release_all();
        settle();
        assert_eq!(rig.count("scene:false"), 0, "closed at once");
        rig.clock.advance(SETTLE_MS - 1);
        settle();
        assert_eq!(rig.count("scene:false"), 0, "not before ten seconds");
        if back {
            rig.room.send(Event::LiveStart);
            wait_for("heard again", || rig.logged("live").len() == 2);
            rig.clock.advance(100 * SETTLE_MS);
            settle();
            assert_eq!(rig.count("scene:false"), 0);
        } else {
            rig.clock.advance(1);
            wait_for("closed", || rig.count("scene:false") == 1);
        }
        rig.stage.off(&rig.client);
    }
}

/// 验收 4：没在播时 `on`（人手动开）：交了场景，下播也不关；`off` 以后再自己连，照在不在播算（没在播，不交）。
#[test]
fn on_by_hand_stays_until_off() {
    let rig = rig("air-forced", Says::NotLive);
    rig.connect(&all());
    wait_for("waiting", || rig.air() == View::Waiting);
    let venue = rig
        .stage
        .on(&rig.client, Some(90001), &all(), None)
        .unwrap();
    assert_eq!(venue.session, "s1");
    assert_eq!(rig.count("scene:true"), 1);
    assert_eq!(rig.air(), View::Forced);
    assert_eq!(rig.room.opened.lock().unwrap().len(), 1, "not reconnected");
    rig.room.send(chat(1001, "样本观众甲", "主播好", false));
    wait_for("the write", || rig.count("bus.call:write") == 1);
    rig.room.send(Event::LiveEnd);
    rig.clock.advance(100 * SETTLE_MS);
    settle();
    assert_eq!(rig.count("scene:false"), 0);
    rig.stage.off(&rig.client);
    assert_eq!(rig.count("scene:false"), 1);
    rig.connect(&all());
    wait_for("waiting again", || rig.air() == View::Waiting);
    settle();
    assert_eq!(rig.count("scene:true"), 1);
}

/// 验收 5：读不到在不在播：当成在播，交了场景，`status` 说读不到。
#[test]
fn unknown_counts_as_live() {
    let rig = rig("air-unknown", Says::Unknown);
    rig.connect(&all());
    wait_for("the scene", || rig.count("scene:true") == 1);
    assert_eq!(rig.air(), View::Unknown);
}

/// 验收 6：重连以后照新读到的：在播时断了、重连读到没在播，10 秒以后关；再重连读到在播，再交。还没连上的不交。
#[test]
fn a_reconnection_follows_what_it_reads() {
    let rig = rig("air-reconnect", Says::Nothing);
    rig.connect(&all());
    settle();
    assert_eq!(rig.air(), View::Checking);
    assert_eq!(rig.count("scene:true"), 0);
    rig.room.send(connected(Some(true)));
    wait_for("the scene", || rig.count("scene:true") == 1);
    rig.room.send(Event::Connection(Connection::Disconnected {
        reason: Disconnect::Network("closed by server".into()),
        retry_in_ms: 1_000,
    }));
    rig.room.send(connected(Some(false)));
    wait_for("heard", || rig.logged("connection").len() == 3);
    rig.clock.advance(SETTLE_MS);
    wait_for("closed", || rig.count("scene:false") == 1);
    rig.room.send(connected(Some(true)));
    wait_for("the scene again", || rig.count("scene:true") == 2);
    assert_eq!(rig.air(), View::Live);
}

/// 开播时交不成（引擎被别的包占着）：关掉（同 `off`），叫重开不成的那个钩子；连接断了。
#[test]
fn a_refused_hand_over_stops_and_calls_the_hook() {
    let rig = rig("air-refused", Says::Live);
    rig.core.answer("bus.call", |params| match params["method"].as_str() {
        Some("scene") if params["params"]["on"] == true => Err(
            json!({"code": -32010, "message": "no", "data": {"reason": "method_failed", "code": "busy"}}),
        ),
        _ => Ok(json!({"plain_after_ms": 0, "names": []})),
    });
    let called: Arc<Mutex<Vec<OnError>>> = Arc::default();
    let seen = Arc::clone(&called);
    rig.stage.when_reopen_fails(Arc::new(move |why: &OnError| {
        seen.lock().unwrap().push(why.clone());
    }));
    rig.connect(&all());
    wait_for("the hook", || !called.lock().unwrap().is_empty());
    assert_eq!(*called.lock().unwrap(), [OnError::Refused(Refused::Busy)]);
    assert!(rig.stage.snapshot().is_none());
    assert_eq!(rig.count("scene:false"), 0, "nothing was handed over");
}

/// 没在播的时候直播会话被删了：照旧重开会话，不交场景。
#[test]
fn a_deleted_session_while_waiting_is_reopened_without_a_scene() {
    let rig = rig("air-reopen", Says::NotLive);
    rig.connect(&all());
    wait_for("waiting", || rig.air() == View::Waiting);
    rig.gone.lock().unwrap().insert("s1".into());
    rig.stage.set_sandbox(&rig.client, true);
    wait_for("reopened", || rig.count("venue.session") == 2);
    wait_for("the new session", || {
        rig.stage.snapshot().unwrap().venue.session == "s2"
    });
    settle();
    assert_eq!(rig.count("scene:true"), 0);
    rig.room.send(Event::LiveStart);
    wait_for("the scene", || rig.count("scene:true") == 1);
    let scene = rig
        .core
        .calls()
        .into_iter()
        .find(|(_, params)| params["method"] == "scene")
        .unwrap();
    assert_eq!(scene.1["params"]["session"], "s2");
}
