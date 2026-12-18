//! 要判的行的测试共用的台子：能扣住回答的假核心（[`HeldCore`]）、在自己的线程上跑的记行的那一头、照序号排好的判官答法。
//!
//! 假核心：`session.send` 交从 10 起的序号；`venue.records` 的「这一条」写成 `[c] row <序号>`，`model.call` 从请求里认出是
//! 哪一条，照 [`Script`] 扣住、答该接（默认）、答不该接或者拒绝；`conversation.write` 照 [`Script::busy`] 回 `busy`，别的
//! 回成。

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use miyu_ext::Extension;
use serde_json::{Map, Value, json};

use super::super::{Desk, Inbox, Tally};
use super::venue;
use crate::bench::Probe;
use crate::clock::ManualClock;
use crate::eventlog::EventLog;
use crate::judge::Referee;
use crate::lines::{Entry, Kind};
use crate::pump::Watch;
use crate::reply::Rules;
use crate::testdir::TempDir;
use crate::testing::{HeldCore, Hold};

/// 判官答该接：五维都是 7。
pub const YES: &str = r#"{"relevance": 7, "willingness": 7, "social": 7, "timing": 7, "continuity": 7, "should_reply": true, "to_bot": false, "substance": true, "severity": 0, "reason": "观众在问问题"}"#;
/// 判官答不该接：五维都是 2。
pub const NO: &str = r#"{"relevance": 2, "willingness": 2, "social": 2, "timing": 2, "continuity": 2, "should_reply": false, "to_bot": false, "substance": false, "severity": 0, "reason": "只是刷屏"}"#;

/// 扣住的回答最多扣多久（测试放开以前不会到）。
const HOLD_MAX: Duration = Duration::from_secs(8);

/// 判官怎么答：照序号。
#[derive(Default)]
pub struct Script {
    /// 这几条的 `model.call` 扣住，等测试放开（[`Hold::release`] 序号）。
    pub held: Mutex<HashSet<u64>>,
    /// 每一条都扣住。
    pub hold_all: AtomicBool,
    /// 答什么：`Ok` 是回答的字，`Err` 是核心拒绝的原因码；没写的答 [`YES`]。
    pub answers: Mutex<HashMap<u64, Result<&'static str, &'static str>>>,
    /// 这几条的 `conversation.write` 回 `busy`。
    pub busy: Mutex<HashSet<u64>>,
}

/// 台子。丢掉时放开扣着的、关上排队。
pub struct Court {
    pub core: HeldCore,
    pub hold: Arc<Hold>,
    pub script: Arc<Script>,
    pub inbox: Arc<Inbox>,
    pub tally: Arc<Mutex<Tally>>,
    pub watch: Arc<Mutex<Watch>>,
    pub probe: Probe,
    pub dir: TempDir,
    done: Receiver<()>,
}

fn refused(reason: &str) -> Value {
    json!({"code": -32010, "message": "refused", "data": {"reason": reason}})
}

/// `model.call` 的请求里这一条的序号（`[c] row <序号>`）。
fn row_seq(params: &Value) -> u64 {
    let user = params["messages"][1]["text"].as_str().unwrap_or_default();
    let (_, rest) = user.split_once("[c] row ").unwrap_or(("", "0"));
    rest.chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap_or(0)
}

/// 起台子：接弹幕的规矩 `rules`，直播会话的人格 `p1`，判官 `referee`；后台日志写进临时目录 `name`。
pub fn court(name: &str, rules: Rules, referee: Referee) -> Court {
    court_with(name, rules, referee, |desk| desk)
}

/// 同 [`court`]，起线程以前再照 `prepare` 改一下记行的那一头（等判的上限、让哪一条的判断崩掉）。
pub fn court_with(
    name: &str,
    rules: Rules,
    referee: Referee,
    prepare: impl FnOnce(Desk) -> Desk,
) -> Court {
    let (core, client) = HeldCore::start(Extension::new("t", "0"), &Map::new());
    let hold = Arc::new(Hold::default());
    let script = Arc::new(Script::default());
    let seq = AtomicU64::new(10);
    core.answer("session.send", move |_| {
        Ok(json!({"events": [seq.fetch_add(1, Ordering::SeqCst)]}))
    });
    core.answer("venue.records", |params| {
        Ok(json!({"records": "[r] before\n", "current": format!("[c] row {}", params["msg"]), "count": 1}))
    });
    core.answer("persona.read", |_| Ok(json!({"text": "A cheerful voice."})));
    let (gate, said) = (Arc::clone(&hold), Arc::clone(&script));
    core.answer("model.call", move |params| {
        let seq = row_seq(params);
        let hold_it =
            said.hold_all.load(Ordering::SeqCst) || said.held.lock().unwrap().contains(&seq);
        if hold_it {
            gate.wait(&seq.to_string(), HOLD_MAX);
        }
        let answer = said.answers.lock().unwrap().get(&seq).copied();
        match answer.unwrap_or(Ok(YES)) {
            Ok(text) => Ok(json!({"text": text, "provider": "p", "model": "m", "usage": {}})),
            Err(reason) => Err(refused(reason)),
        }
    });
    let busy = Arc::clone(&script);
    core.answer("bus.call", move |params| match params["method"].as_str() {
        Some("write") => {
            let seq = params["params"]["seq"].as_u64().unwrap_or(0);
            if busy.busy.lock().unwrap().contains(&seq) {
                return Err(json!({"code": -32010, "message": "full",
                                  "data": {"reason": "method_failed", "code": "busy"}}));
            }
            Ok(json!({}))
        }
        Some("status") => Ok(json!({"plain_after_ms": 0})),
        _ => Ok(json!({"plugins": [], "names": []})),
    });
    let dir = TempDir::new(name);
    let tally = Arc::new(Mutex::new(Tally::default()));
    let watch = Arc::new(Mutex::new(Watch::default()));
    let desk = Desk::new(
        client,
        venue(),
        Arc::new(EventLog::new(Some(dir.path()))),
        Arc::clone(&tally),
        Arc::new(ManualClock::default()),
        Arc::new(referee),
    )
    .watch(Arc::clone(&watch))
    .rules(rules, "p1".to_string());
    let desk = prepare(desk);
    let (inbox, probe) = (desk.queue(), desk.probe());
    let (finished, done) = channel();
    std::thread::spawn(move || {
        desk.run();
        let _ = finished.send(());
    });
    Court {
        core,
        hold,
        script,
        inbox,
        tally,
        watch,
        probe,
        dir,
        done,
    }
}

/// 要判的一条普通弹幕：观众 `id` 发的 `text`。
pub fn plain(id: u64, text: &str) -> Entry {
    Entry {
        external: format!("live:u{id}"),
        name: format!("样本观众{id}"),
        text: text.into(),
        kind: Kind::Plain,
        words: Vec::new(),
        judged: true,
    }
}

/// 要判的一条点名叫 AI 的弹幕。
pub fn named(id: u64, text: &str) -> Entry {
    Entry {
        kind: Kind::Named,
        ..plain(id, text)
    }
}

/// 最多等 5 秒；等不到的说是在等什么。
pub fn wait_for(label: &str, what: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !what() {
        assert!(Instant::now() < deadline, "waited 5 s for {label}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

impl Court {
    /// 排一条要记的。
    pub fn push(&self, entry: Entry) {
        self.inbox.push(entry);
    }

    /// 假核心收到的某个方法的参数，照先后。
    pub fn sent(&self, method: &str) -> Vec<Value> {
        self.core
            .calls()
            .into_iter()
            .filter(|(name, _)| name == method)
            .map(|(_, params)| params)
            .collect()
    }

    /// 告诉引擎的那几次 `conversation.write` 的参数，照先后。
    pub fn writes(&self) -> Vec<Value> {
        self.sent("bus.call")
            .into_iter()
            .filter(|params| params["method"] == "write")
            .map(|params| params["params"].clone())
            .collect()
    }

    /// 告诉引擎的序号，照先后。
    pub fn written(&self) -> Vec<u64> {
        self.writes()
            .iter()
            .filter_map(|write| write["seq"].as_u64())
            .collect()
    }

    /// 记进会话的条数。
    pub fn recorded(&self) -> usize {
        self.sent("session.send").len()
    }

    /// 判完了几次（流量里的数）。
    pub fn judged(&self) -> u64 {
        self.watch.lock().unwrap().replies.judged
    }

    /// 后台日志里 `decided` 的那几行。
    pub fn decided(&self) -> Vec<Value> {
        std::fs::read_to_string(self.dir.path().join(crate::eventlog::FILE))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|line| line["kind"] == "decided")
            .collect()
    }

    /// 关上排队（直播关掉时 `off` 做的），交回记行的那一头多久退出了；2 秒还没退出的测试失败。
    pub fn close(&self) -> Duration {
        let began = Instant::now();
        self.inbox.close();
        let stopped = self.done.recv_timeout(Duration::from_secs(2));
        assert!(stopped.is_ok(), "the desk did not stop within 2 s");
        began.elapsed()
    }
}

impl Drop for Court {
    fn drop(&mut self) {
        self.hold.release_all();
        self.inbox.close();
    }
}
