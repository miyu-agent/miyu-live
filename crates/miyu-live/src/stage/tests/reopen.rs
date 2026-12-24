//! 直播会话被删了自己重开（施工 LV-48 验收第 4 条），对着能扣住回答的假核心：`session.send` 回 `session_not_found` 时
//! 照 `on` 的路重开（`venue.session`、说明、标题、交场景、报插件），这一条在新的会话里记、交；排着等判的丢掉、记数，
//! 旧会话里问判官的回答回来以后不交；重开被拒时关掉、叫钩子；`session.configure` 回它时同样重开；日志里有 `reopened`。

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use miyu_ext::{Core, Extension};
use serde_json::{Map, Value, json};

use super::{FakeRoom, OnError, Refused, Settings, Stage, all};
use crate::clock::SystemClock;
use crate::eventlog::EventLog;
use crate::pump::tests::chat;
use crate::testdir::TempDir;
use crate::testing::{HeldCore, Hold};

const YES: &str = r#"{"relevance": 7, "willingness": 7, "social": 7, "timing": 7, "continuity": 7, "should_reply": true}"#;

struct Live {
    core: HeldCore,
    client: Core,
    stage: Stage,
    room: FakeRoom,
    dir: TempDir,
    hold: Arc<Hold>,
    /// 这几个会话已经删了：带它们的调用回 `session_not_found`。
    gone: Arc<Mutex<HashSet<String>>>,
    /// 第一次以后的 `venue.session` 一律拒。
    refuse: Arc<AtomicBool>,
}

fn not_found() -> Value {
    json!({"code": -32010, "message": "会话不存在。", "data": {"reason": "session_not_found"}})
}

/// 假核心：`venue.session` 依次交新造的 `s1`、`s2`……；`session.send` 交从 10 起的序号；判官照答该接（序号在 `hold` 的
/// 名单里时扣着）。
fn live(name: &str) -> Live {
    let (core, client) = HeldCore::start(Extension::new("t", "0"), &Map::new());
    let gone: Arc<Mutex<HashSet<String>>> = Arc::default();
    let refuse = Arc::new(AtomicBool::new(false));
    let opened = AtomicU64::new(0);
    let refusing = Arc::clone(&refuse);
    core.answer("venue.session", move |_| {
        let n = opened.fetch_add(1, Ordering::SeqCst) + 1;
        if n > 1 && refusing.load(Ordering::SeqCst) {
            return Err(json!({"code": -32010, "message": "no", "data": {"reason": "denied"}}));
        }
        Ok(json!({"session": format!("s{n}"), "created": true}))
    });
    core.answer("session.note", |_| Ok(json!({"events": [1]})));
    core.answer("session.set_meta", |_| Ok(json!({})));
    core.answer("venue.plugins", |_| Ok(json!({})));
    let seq = AtomicU64::new(10);
    let deleted = Arc::clone(&gone);
    core.answer("session.send", move |params| {
        let session = params["session"].as_str().unwrap_or_default();
        if deleted.lock().unwrap().contains(session) {
            return Err(not_found());
        }
        Ok(json!({"events": [seq.fetch_add(1, Ordering::SeqCst)]}))
    });
    let deleted = Arc::clone(&gone);
    core.answer("session.configure", move |params| {
        let session = params["session"].as_str().unwrap_or_default();
        if deleted.lock().unwrap().contains(session) {
            return Err(not_found());
        }
        Ok(json!({}))
    });
    core.answer("bus.call", |params| match params["method"].as_str() {
        Some("status") => Ok(json!({"plain_after_ms": 0})),
        _ => Ok(json!({"plugins": [], "names": []})),
    });
    core.answer("venue.records", |params| {
        Ok(json!({"records": "", "current": format!("[c] row {}", params["msg"])}))
    });
    core.answer("persona.read", |_| Ok(json!({"text": ""})));
    let hold = Arc::new(Hold::default());
    let gate = Arc::clone(&hold);
    core.answer("model.call", move |params| {
        let user = params["messages"][1]["text"].as_str().unwrap_or_default();
        if user.contains("[c] row 10") {
            gate.wait("10", Duration::from_secs(8));
        }
        Ok(json!({"text": YES, "provider": "p", "model": "m"}))
    });
    let dir = TempDir::new(name);
    let room = FakeRoom::default();
    let stage = Stage::new(
        Arc::new(room.clone()),
        Arc::new(EventLog::new(Some(dir.path()))),
        Arc::new(SystemClock::default()),
    );
    Live {
        core,
        client,
        stage,
        room,
        dir,
        hold,
        gone,
        refuse,
    }
}

fn wait_for(label: &str, what: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !what() {
        assert!(Instant::now() < deadline, "waited 5 s for {label}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

impl Live {
    fn sent(&self, method: &str) -> Vec<Value> {
        self.core
            .calls()
            .into_iter()
            .filter(|(name, _)| name == method)
            .map(|(_, params)| params)
            .collect()
    }

    fn writes(&self) -> Vec<Value> {
        self.sent("bus.call")
            .into_iter()
            .filter(|params| params["method"] == "write")
            .map(|params| params["params"].clone())
            .collect()
    }

    fn scenes(&self) -> Vec<Value> {
        self.sent("bus.call")
            .into_iter()
            .filter(|params| params["method"] == "scene" && params["params"]["on"] == true)
            .map(|params| params["params"]["session"].clone())
            .collect()
    }

    fn logged(&self, kind: &str) -> Vec<Value> {
        std::fs::read_to_string(self.dir.path().join(crate::eventlog::FILE))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|line| line["kind"] == kind)
            .collect()
    }

    fn delete(&self, session: &str) {
        self.gone.lock().unwrap().insert(session.to_string());
    }
}

/// 会话被删了：下一条弹幕 `session.send` 回 `session_not_found`，照 `on` 的路重开（`venue.session` 两次、说明、标题、交场景、
/// 报插件都到了新的 `s2`），这一条在 `s2` 里重记一次、交给引擎；开着的样子里的会话换成了 `s2`；日志里有 `reopened`。
#[test]
fn a_deleted_session_is_reopened_and_the_line_recorded_again() {
    let live = live("stage-reopen-basic");
    live.stage.on(&live.client, Some(1), &all(), None).unwrap();
    assert_eq!(live.stage.snapshot().unwrap().venue.session, "s1");
    live.delete("s1");
    live.room.send(chat(1001, "样本观众甲", "主播好", false));
    // 假核心收到 `write` 的时候记行的那一头还没记数：等记数。
    wait_for("the write", || {
        live.stage
            .snapshot()
            .is_some_and(|now| now.tally.written == 1)
    });
    assert_eq!(live.writes().len(), 1);
    let sends: Vec<(Value, Value)> = live
        .sent("session.send")
        .iter()
        .map(|params| (params["session"].clone(), params["text"].clone()))
        .collect();
    assert_eq!(
        sends,
        [
            (json!("s1"), json!("主播好")),
            (json!("s2"), json!("主播好"))
        ]
    );
    assert_eq!(live.sent("venue.session").len(), 2);
    assert!(live.sent("venue.session")[1].get("fresh").is_none());
    let noted: Vec<Value> = live
        .sent("session.note")
        .iter()
        .map(|p| p["session"].clone())
        .collect();
    assert_eq!(noted, [json!("s1"), json!("s2")]);
    let titled: Vec<Value> = live
        .sent("session.set_meta")
        .iter()
        .map(|p| p["session"].clone())
        .collect();
    assert_eq!(titled, [json!("s1"), json!("s2")]);
    assert_eq!(live.scenes(), [json!("s1"), json!("s2")]);
    assert_eq!(live.sent("venue.plugins").len(), 2);
    assert_eq!(live.writes()[0]["seq"], 10);
    assert_eq!(live.writes()[0]["text"], "主播好");
    let now = live.stage.snapshot().unwrap();
    assert_eq!(now.venue.session, "s2");
    assert_eq!(
        (now.tally.written, now.tally.send_failed, now.tally.stale),
        (1, 0, 0)
    );
    let reopened = live.logged("reopened");
    assert_eq!(reopened.len(), 1);
    assert_eq!(
        (&reopened[0]["old"], &reopened[0]["new"]),
        (&json!("s1"), &json!("s2"))
    );
    live.stage.off(&live.client);
}

/// 重开以前排着等判的（记在旧会话里，判官的回答扣着）丢掉、记进 `stale`；新的那一条照常判、交；放开旧会话里扣着的回答
/// 以后，它不交到新会话里去。
#[test]
fn lines_waiting_in_the_old_session_are_dropped() {
    let live = live("stage-reopen-stale");
    live.stage
        .on(&live.client, Some(1), &Settings::default(), None)
        .unwrap();
    live.room.send(chat(1001, "样本观众甲", "第一条", false));
    live.hold.wait_inside(1, Duration::from_secs(5));
    live.delete("s1");
    live.room.send(chat(1002, "样本观众乙", "第二条", false));
    wait_for("the new line", || live.writes().len() == 1);
    assert_eq!(live.writes()[0]["text"], "第二条");
    assert_eq!(live.writes()[0]["seq"], 11);
    assert_eq!(live.stage.snapshot().unwrap().tally.stale, 1);
    live.hold.release_all();
    wait_for("the old judge", || live.hold.inside() == 0);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(live.writes().len(), 1, "{:?}", live.writes());
    assert!(live.logged("decided").iter().all(|line| line["seq"] != 10));
    assert_eq!(live.logged("reopened")[0]["dropped"], 1);
    live.stage.off(&live.client);
}

/// 重开被拒（`venue.session` 拒了）：关掉（关场景、不再记），叫重开不成的钩子（原因照 `on` 的错），日志里有 `reopen_failed`。
#[test]
fn a_refused_reopen_closes_and_tells_the_hook() {
    let live = live("stage-reopen-refused");
    let told: Arc<Mutex<Vec<OnError>>> = Arc::default();
    let seen = Arc::clone(&told);
    live.stage.when_reopen_fails(Arc::new(move |why: &OnError| {
        seen.lock().unwrap().push(why.clone());
    }));
    live.stage.on(&live.client, Some(1), &all(), None).unwrap();
    live.delete("s1");
    live.refuse.store(true, Ordering::SeqCst);
    live.room.send(chat(1001, "样本观众甲", "主播好", false));
    wait_for("the hook", || !told.lock().unwrap().is_empty());
    assert!(live.stage.snapshot().is_none(), "closed");
    let told = told.lock().unwrap().clone();
    assert!(
        matches!(&told[..], [OnError::Refused(Refused::Core { code, .. })] if code == "denied"),
        "{told:?}"
    );
    assert!(live.writes().is_empty());
    assert_eq!(live.logged("reopen_failed").len(), 1);
    let closed = live
        .sent("bus.call")
        .iter()
        .any(|params| params["method"] == "scene" && params["params"]["on"] == false);
    assert!(closed, "the scene was closed");
}

/// 开着时改沙盒，`session.configure` 回 `session_not_found`：`Stage` 交给记行的那一头，同样重开。
#[test]
fn a_deleted_session_found_by_configure_is_reopened() {
    let live = live("stage-reopen-configure");
    live.stage.on(&live.client, Some(1), &all(), None).unwrap();
    live.delete("s1");
    live.stage.set_sandbox(&live.client, true);
    wait_for("reopened", || {
        live.stage
            .snapshot()
            .is_some_and(|now| now.venue.session == "s2")
    });
    assert_eq!(live.sent("venue.session").len(), 2);
    live.stage.off(&live.client);
}
