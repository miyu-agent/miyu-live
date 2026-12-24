//! 直播会话的上下文上限（施工 LV-74），对着一个会压缩的假核心、手拨的钟：什么时候设、设几次，什么时候先压、怎么探压完了，
//! 出错、超时怎么办。开直播那一层（压完才交场景、来的行留着）在 `stage/tests/cap.rs`。

use std::sync::{Arc, Mutex};

use miyu_ext::{Core, FakeCore};
use serde_json::{Value, json};

use super::{CONTEXT, Cap, FILE, PROBE_MS, WAIT_MS};
use crate::clock::ManualClock;
use crate::eventlog::EventLog;
use crate::testdir::TempDir;

/// 假核心的会话现在怎样：照它答 `session.compact`，和真的一样。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Now {
    /// 有能压的：收下，变成在压。
    Full,
    /// 有一轮在跑（在压的也是）：`turn_running`。
    Busy,
    /// 没有新内容：`nothing_to_compact`。
    Empty,
    /// 别的错。
    Broken,
}

/// 核心拒绝的样子。
pub fn refusal(reason: &str) -> Value {
    json!({"code": -32010, "message": "no", "data": {"reason": reason}})
}

/// 照 `now` 答一次 `session.compact`。
pub fn compact(now: &Mutex<Now>) -> Result<Value, Value> {
    let mut now = now.lock().unwrap();
    match *now {
        Now::Full => {
            *now = Now::Busy;
            Ok(json!({"events": [7]}))
        }
        Now::Busy => Err(refusal("turn_running")),
        Now::Empty => Err(refusal("nothing_to_compact")),
        Now::Broken => Err(refusal("needs_approval")),
    }
}

struct Rig {
    core: FakeCore,
    client: Core,
    now: Arc<Mutex<Now>>,
    clock: ManualClock,
    dir: TempDir,
}

impl Rig {
    fn new(name: &str, now: Now) -> Rig {
        let (core, client) = crate::testing::rig();
        let now = Arc::new(Mutex::new(now));
        let answering = Arc::clone(&now);
        core.answer("session.compact", move |_| compact(&answering));
        Rig {
            core,
            client,
            now,
            clock: ManualClock::default(),
            dir: TempDir::new(name),
        }
    }

    /// 重新起来一次的包：同一个状态目录，内存里的都从头来。
    fn cap(&self) -> Cap {
        let log = Arc::new(EventLog::new(Some(self.dir.path())));
        Cap::new(log, Arc::new(self.clock.clone()))
    }

    fn set_now(&self, now: Now) {
        *self.now.lock().unwrap() = now;
    }

    /// 假核心收到的 `method` 的参数。
    fn sent(&self, method: &str) -> Vec<Value> {
        crate::testing::calls(&self.core)
            .into_iter()
            .filter(|(name, _)| name == method)
            .map(|(_, params)| params)
            .collect()
    }

    fn compacts(&self) -> usize {
        self.sent("session.compact").len()
    }

    /// 状态目录里的记录。
    fn recorded(&self) -> Value {
        std::fs::read_to_string(self.dir.path().join(FILE))
            .map_or(Value::Null, |text| serde_json::from_str(&text).unwrap())
    }

    /// 后台日志里压缩的那几条说了什么。
    fn said(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.path().join(crate::eventlog::FILE))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|line| line["kind"] == "context")
            .filter_map(|line| line["compact"].as_str().map(str::to_string))
            .collect()
    }
}

/// 核心的压缩线（`miyu-kernel` 的 `Compaction::line`，出厂的数）：上限的 85% 和「上限 − 输出预留 − 余量」里小的那个。
fn line(context: u64, max_output: Option<u64>) -> u64 {
    let reserve = max_output.map_or(20_000, |most| most.min(20_000));
    let margin = (context * 5 / 100).min(13_000);
    (context - reserve - margin).min(context * 85 / 100)
}

/// 上限算出来的压缩线是 79750；模型的最大输出很小的最高到 89250。
#[test]
fn the_limit_puts_the_line_where_it_was_asked() {
    assert_eq!(CONTEXT, 105_000);
    for most in [None, Some(20_000), Some(128_000)] {
        assert_eq!(line(CONTEXT, most), 79_750);
    }
    assert_eq!(line(CONTEXT, Some(4_096)), 89_250);
}

/// 新造的会话：设一次、记下，不压；再开、包重新起来以后再开，都不再碰（人用 `/context` 改了的照人的）。
#[test]
fn a_new_session_is_set_once_and_not_compacted() {
    let rig = Rig::new("cap-new", Now::Full);
    let cap = rig.cap();
    cap.opened(&rig.client, "s1", true);
    assert_eq!(
        rig.sent("session.configure"),
        [json!({"session": "s1", "context": 105_000})]
    );
    assert_eq!(rig.recorded(), json!({"s1": 105_000}));
    assert!(!cap.pressing("s1"));
    assert!(cap.ready(&rig.client, "s1", true));
    cap.opened(&rig.client, "s1", false);
    rig.cap().opened(&rig.client, "s1", false);
    assert_eq!(rig.sent("session.configure").len(), 1);
    assert_eq!(rig.compacts(), 0);
}

/// 找回来的、没记过的：设一次，马上开始压；一秒探一次，还在压的接着等，压完了探一次就停，不会又开始压。
#[test]
fn a_found_session_is_set_once_and_compacted_first() {
    let rig = Rig::new("cap-found", Now::Full);
    let cap = rig.cap();
    cap.opened(&rig.client, "s1", false);
    assert_eq!(rig.sent("session.configure").len(), 1);
    assert_eq!(
        rig.sent("session.compact"),
        [json!({"session": "s1"})],
        "it starts at once"
    );
    assert!(cap.pressing("s1") && !cap.pressing("s2"));
    assert!(cap.ready(&rig.client, "s2", true), "another session");
    rig.clock.advance(PROBE_MS - 1);
    assert!(!cap.ready(&rig.client, "s1", true));
    assert_eq!(rig.compacts(), 1, "not before a second");
    rig.clock.advance(1);
    assert!(!cap.ready(&rig.client, "s1", true));
    assert!(!cap.ready(&rig.client, "s1", true));
    assert_eq!(rig.compacts(), 2, "once a second");
    rig.set_now(Now::Empty);
    rig.clock.advance(PROBE_MS);
    assert!(cap.ready(&rig.client, "s1", true));
    rig.clock.advance(PROBE_MS);
    assert!(cap.ready(&rig.client, "s1", true));
    assert_eq!(rig.compacts(), 3, "done is done");
    assert_eq!(rig.said(), ["started", "done"]);
    cap.opened(&rig.client, "s1", false);
    rig.cap().opened(&rig.client, "s1", false);
    assert_eq!(rig.sent("session.configure").len(), 1);
    assert_eq!(rig.compacts(), 3);
}

/// 没人等的时候一直探到压完，不算时间；要交场景了才从那时起算，满 60 秒照常交，记一条。
#[test]
fn the_sixty_seconds_count_from_when_the_scene_is_wanted() {
    let rig = Rig::new("cap-timeout", Now::Full);
    let cap = rig.cap();
    cap.opened(&rig.client, "s1", false);
    rig.clock.advance(WAIT_MS * 2);
    assert!(!cap.ready(&rig.client, "s1", false));
    assert!(!cap.ready(&rig.client, "s1", true));
    rig.clock.advance(WAIT_MS - 1);
    assert!(!cap.ready(&rig.client, "s1", true));
    rig.clock.advance(1);
    assert!(cap.ready(&rig.client, "s1", true));
    assert!(!cap.pressing("s1"));
    assert_eq!(rig.said(), ["started", "timeout"]);
}

/// 上一次没压成（或者又有了够压的）：探的那一次被收下、重新开始压，探到这里就停，不会一遍一遍地压。
#[test]
fn a_probe_that_starts_it_again_is_the_last_one() {
    let rig = Rig::new("cap-again", Now::Full);
    let cap = rig.cap();
    cap.opened(&rig.client, "s1", false);
    rig.set_now(Now::Full);
    rig.clock.advance(PROBE_MS);
    assert!(cap.ready(&rig.client, "s1", true));
    rig.clock.advance(PROBE_MS);
    assert!(cap.ready(&rig.client, "s1", true));
    assert_eq!(rig.compacts(), 2);
    assert_eq!(rig.said(), ["started", "started_again"]);
}

/// 会话里正有一轮在跑：等它完了再压，压完才算。没有能压的、别的错都不等。
#[test]
fn a_running_turn_is_waited_for_and_errors_are_not() {
    let rig = Rig::new("cap-busy", Now::Busy);
    let cap = rig.cap();
    cap.opened(&rig.client, "s1", false);
    assert!(rig.said().is_empty());
    rig.set_now(Now::Full);
    rig.clock.advance(PROBE_MS);
    assert!(!cap.ready(&rig.client, "s1", true), "it starts now");
    rig.set_now(Now::Empty);
    rig.clock.advance(PROBE_MS);
    assert!(cap.ready(&rig.client, "s1", true));
    assert_eq!(rig.said(), ["started", "done"]);
    for (now, said) in [
        (Now::Empty, "nothing_to_compact"),
        (Now::Broken, "needs_approval"),
    ] {
        let rig = Rig::new(&format!("cap-{said}"), now);
        let cap = rig.cap();
        cap.opened(&rig.client, "s1", false);
        assert!(!cap.pressing("s1"));
        assert_eq!((rig.compacts(), rig.said()), (1, vec![said.to_string()]));
        assert_eq!(rig.recorded(), json!({"s1": 105_000}));
    }
}

/// 上限太小（`bad_params`，`data.min`）：照它再设一次、记下它。再被拒的、别的错：不记、不压，下一次开的时候再设。
#[test]
fn too_small_a_limit_is_set_again_at_the_least() {
    let small = |least: u64| {
        json!({"code": -32602, "message": "no",
               "data": {"reason": "bad_params", "field": "context", "min": least}})
    };
    let rig = Rig::new("cap-min", Now::Full);
    rig.core.answer("session.configure", move |params| {
        if params["context"].as_u64() < Some(120_000) {
            return Err(small(120_000));
        }
        Ok(json!({}))
    });
    rig.cap().opened(&rig.client, "s1", false);
    let asked: Vec<Value> = rig
        .sent("session.configure")
        .iter()
        .map(|params| params["context"].clone())
        .collect();
    assert_eq!(asked, [json!(105_000), json!(120_000)]);
    assert_eq!(rig.recorded(), json!({"s1": 120_000}));
    assert_eq!(rig.compacts(), 1);

    for (name, error, tries) in [
        ("cap-min-again", small(130_000), 2),
        ("cap-refused", refusal("needs_approval"), 1),
    ] {
        let rig = Rig::new(name, Now::Full);
        rig.core
            .answer("session.configure", move |_| Err(error.clone()));
        let cap = rig.cap();
        cap.opened(&rig.client, "s1", false);
        assert_eq!(rig.sent("session.configure").len(), tries, "{name}");
        assert_eq!((rig.recorded(), rig.compacts()), (Value::Null, 0));
        assert!(!cap.pressing("s1"));
        cap.opened(&rig.client, "s1", false);
        assert_eq!(rig.sent("session.configure").len(), 2 * tries, "{name}");
    }
}

/// 没有状态目录：记不了，只给新造的设；找回来的不碰。
#[test]
fn without_a_state_directory_only_new_sessions_are_set() {
    let rig = Rig::new("cap-no-dir", Now::Full);
    let cap = Cap::new(Arc::new(EventLog::new(None)), Arc::new(rig.clock.clone()));
    cap.opened(&rig.client, "s1", false);
    assert!(rig.sent("session.configure").is_empty());
    cap.opened(&rig.client, "s2", true);
    assert_eq!(rig.sent("session.configure").len(), 1);
    assert_eq!(rig.compacts(), 0);
}
