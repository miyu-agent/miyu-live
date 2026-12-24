//! 直播会话的上下文上限（施工 LV-74），对着一个会压缩的假核心、手拨的钟：什么时候设、设几次，怎么压、怎么探压完了，要交场景
//! 时怎么叫停，出错怎么办。开直播那一层（在播的时候不压、先叫停再交）在 `stage/tests/cap.rs`。

use std::sync::{Arc, Mutex};

use miyu_ext::{Core, FakeCore};
use serde_json::{Value, json};

use super::{CONTEXT, Cap, FILE, PROBE_MS};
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

/// 照 `now` 答一次 `session.interrupt`：在跑的停下，能压的还在。
pub fn interrupt(now: &Mutex<Now>) -> Result<Value, Value> {
    let mut now = now.lock().unwrap();
    if *now != Now::Busy {
        return Err(refusal("not_running"));
    }
    *now = Now::Full;
    Ok(json!({"events": [8]}))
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
        let answering = Arc::clone(&now);
        core.answer("session.interrupt", move |_| interrupt(&answering));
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

    /// 设过上限几次、记了什么。
    fn capped(&self) -> (usize, Value) {
        (self.sent("session.configure").len(), self.recorded())
    }

    /// 过一秒，照没在播的时候叫一次。
    fn press(&self, cap: &Cap) {
        self.clock.advance(PROBE_MS);
        assert!(cap.due("s1"));
        cap.press(&self.client, "s1");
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
    cap.opened(&rig.client, "s1", false);
    assert!(!cap.due("s1"));
    let again = rig.cap();
    again.opened(&rig.client, "s1", false);
    assert!(!again.due("s1"));
    assert_eq!(rig.sent("session.configure").len(), 1);
    assert_eq!(rig.compacts(), 0);
}

/// 找回来的、没记过的：开的时候不调核心；叫了才开始压，一秒探一次，压完了才设上限、记下；以后不再压、不再设。
#[test]
fn a_found_session_is_compacted_first_and_then_set() {
    let rig = Rig::new("cap-found", Now::Full);
    let cap = rig.cap();
    cap.opened(&rig.client, "s1", false);
    assert!(rig.said().is_empty() && rig.compacts() == 0);
    assert!(cap.due("s1") && !cap.due("s2"));
    cap.press(&rig.client, "s1");
    assert_eq!(rig.sent("session.compact"), [json!({"session": "s1"})]);
    rig.clock.advance(PROBE_MS - 1);
    assert!(!cap.due("s1"), "not before a second");
    rig.clock.advance(1);
    cap.press(&rig.client, "s1");
    assert_eq!(rig.compacts(), 2);
    assert_eq!(rig.capped(), (0, Value::Null), "still compacting");
    rig.set_now(Now::Empty);
    rig.press(&cap);
    assert_eq!(rig.capped(), (1, json!({"s1": 105_000})));
    assert_eq!(rig.said(), ["started", "done"]);
    rig.clock.advance(PROBE_MS);
    assert!(!cap.due("s1"), "done is done");
    cap.press(&rig.client, "s1");
    cap.opened(&rig.client, "s1", false);
    assert!(!cap.due("s1"));
    assert_eq!((rig.compacts(), rig.capped().0), (3, 1));
}

/// 头一次就没有能压的：马上设上限、记下。
#[test]
fn with_nothing_to_compact_it_is_set_at_once() {
    let rig = Rig::new("cap-nothing", Now::Empty);
    let cap = rig.cap();
    cap.opened(&rig.client, "s1", false);
    cap.press(&rig.client, "s1");
    assert_eq!(rig.capped(), (1, json!({"s1": 105_000})));
    assert_eq!(rig.said(), ["nothing_to_compact"]);
    assert!(!cap.due("s1"));
}

/// 压到一半要交场景：叫停一次，不设上限；之后再叫，从头压，压完才设。关了再开、中间开过别的会话，也认得是这里开始的。
#[test]
fn a_compaction_gives_way_and_starts_over() {
    for reopened in [false, true] {
        let rig = Rig::new(&format!("cap-give-way-{reopened}"), Now::Full);
        let cap = rig.cap();
        cap.opened(&rig.client, "s1", false);
        cap.press(&rig.client, "s1");
        if reopened {
            cap.opened(&rig.client, "s2", false);
            cap.opened(&rig.client, "s1", false);
        }
        cap.give_way(&rig.client, "s1");
        cap.give_way(&rig.client, "s1");
        assert_eq!(
            rig.sent("session.interrupt"),
            [json!({"session": "s1", "queued": "send"})]
        );
        assert_eq!(rig.capped(), (0, Value::Null));
        rig.press(&cap);
        rig.set_now(Now::Empty);
        rig.press(&cap);
        assert_eq!(rig.capped(), (1, json!({"s1": 105_000})));
        assert_eq!(rig.said(), ["started", "interrupted", "started", "done"]);
    }
}

/// 没开始过的不叫停：还没叫过的，会话里正有别人的一轮在跑的（等它完了再压）。
#[test]
fn somebody_elses_turn_is_never_interrupted() {
    let rig = Rig::new("cap-busy", Now::Busy);
    let cap = rig.cap();
    cap.opened(&rig.client, "s1", false);
    cap.give_way(&rig.client, "s1");
    cap.press(&rig.client, "s1");
    cap.give_way(&rig.client, "s1");
    assert!(rig.sent("session.interrupt").is_empty() && rig.said().is_empty());
    rig.set_now(Now::Full);
    rig.press(&cap);
    assert_eq!(rig.said(), ["started"]);
}

/// 压完了、还没探到就要交：叫停回 `not_running`，不要紧；之后再叫，补上上限。这当中直播过、又有了新内容的先压再设。
#[test]
fn a_compaction_that_just_finished_is_set_later() {
    for more in [false, true] {
        let rig = Rig::new(&format!("cap-just-done-{more}"), Now::Full);
        let cap = rig.cap();
        cap.opened(&rig.client, "s1", false);
        cap.press(&rig.client, "s1");
        rig.set_now(Now::Empty);
        cap.give_way(&rig.client, "s1");
        assert_eq!(rig.said(), ["started", "not_running"]);
        assert_eq!(rig.capped(), (0, Value::Null));
        if more {
            rig.set_now(Now::Full);
            rig.press(&cap);
            assert_eq!(rig.capped(), (0, Value::Null));
            rig.set_now(Now::Empty);
        }
        rig.press(&cap);
        assert_eq!(rig.capped(), (1, json!({"s1": 105_000})));
    }
}

/// 探的那一次又被收下（上一次没压成，或者又有了够压的）、别的错：不设、不记，不再试；又开始了的那一次叫停，不留到开播以后。
/// 下次连上再来。
#[test]
fn a_failed_compaction_is_left_until_the_next_connection() {
    for again in [true, false] {
        let rig = Rig::new(&format!("cap-failed-{again}"), Now::Full);
        let cap = rig.cap();
        cap.opened(&rig.client, "s1", false);
        cap.press(&rig.client, "s1");
        rig.set_now(if again { Now::Full } else { Now::Broken });
        rig.press(&cap);
        let said: &[&str] = if again {
            &["started", "started_again", "interrupted"]
        } else {
            &["started", "needs_approval"]
        };
        assert_eq!(rig.said(), said);
        rig.clock.advance(100 * PROBE_MS);
        assert!(!cap.due("s1"));
        cap.press(&rig.client, "s1");
        cap.give_way(&rig.client, "s1");
        assert_eq!(rig.compacts(), 2);
        assert_eq!(rig.sent("session.interrupt").len(), usize::from(again));
        assert_eq!(rig.capped(), (0, Value::Null));
        cap.opened(&rig.client, "s1", false);
        rig.set_now(Now::Empty);
        rig.press(&cap);
        assert_eq!(rig.capped(), (1, json!({"s1": 105_000})));
    }
}

/// 上限太小（`bad_params`，`data.min`）：照它再设一次、记下它。再被拒的、别的错：不记，下次连上再设。
#[test]
fn too_small_a_limit_is_set_again_at_the_least() {
    let small = |least: u64| {
        json!({"code": -32602, "message": "no",
               "data": {"reason": "bad_params", "field": "context", "min": least}})
    };
    let rig = Rig::new("cap-min", Now::Empty);
    rig.core.answer("session.configure", move |params| {
        if params["context"].as_u64() < Some(120_000) {
            return Err(small(120_000));
        }
        Ok(json!({}))
    });
    let cap = rig.cap();
    cap.opened(&rig.client, "s1", false);
    cap.press(&rig.client, "s1");
    let asked: Vec<Value> = rig
        .sent("session.configure")
        .iter()
        .map(|params| params["context"].clone())
        .collect();
    assert_eq!(asked, [json!(105_000), json!(120_000)]);
    assert_eq!(rig.recorded(), json!({"s1": 120_000}));

    for (name, error, tries) in [
        ("cap-min-again", small(130_000), 2),
        ("cap-refused", refusal("needs_approval"), 1),
    ] {
        let rig = Rig::new(name, Now::Empty);
        rig.core
            .answer("session.configure", move |_| Err(error.clone()));
        let cap = rig.cap();
        for connection in 1..=2 {
            cap.opened(&rig.client, "s1", false);
            rig.press(&cap);
            assert_eq!(rig.capped(), (connection * tries, Value::Null), "{name}");
            rig.clock.advance(PROBE_MS);
            assert!(!cap.due("s1"));
        }
    }
}

/// 没有状态目录：记不了，只给新造的设；找回来的不碰。
#[test]
fn without_a_state_directory_only_new_sessions_are_set() {
    let rig = Rig::new("cap-no-dir", Now::Full);
    let cap = Cap::new(Arc::new(EventLog::new(None)), Arc::new(rig.clock.clone()));
    cap.opened(&rig.client, "s1", false);
    assert!(!cap.due("s1"));
    cap.opened(&rig.client, "s2", true);
    assert_eq!(rig.sent("session.configure").len(), 1);
    assert_eq!(rig.compacts(), 0);
}
