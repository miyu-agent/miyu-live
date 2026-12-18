//! 并行问判官（施工 LV-35 丁第 2 条和「实现上的要求」）：调核心的 `model.call` 是阻塞的，判官的请求放在自己的几个线程上，
//! 同时在路上的最多 [`BENCH_MAX`] 个，再多的排着等。判完的结果（[`Verdict`]）排回记行的那一头的 [`Inbox`]，在那一个线程
//! 上照先后交给引擎（[`crate::lineup`]），所以交给引擎的先后只有一处管。
//!
//! 线程是要用时才起的：排进来一件、没有闲着的线程、还不到上限，就起一个；起来的线程做完一件接着取下一件，没有了就等着。
//! 直播关掉（[`Bench::close`]，记行的那一头退出时也会关）：排着等判的清空，等着的线程马上退出；正在问判官的线程不能
//! 打断（`model.call` 阻塞着），它问完以后照样把结果交给 [`Inbox`]，关了的 [`Inbox`] 不收，然后它看到关了就退出。所以
//! `off` 不等判官，之后放开的回答也不会再引起 `conversation.write`。
//!
//! 排着等判的最多 [`JOBS_MAX`] 条（施工 LV-41 丙）：再来的时候把排得最久、还没开始问的那一条拿掉（[`Submit::Bumped`]），
//! 调用的一方当它没看到；已经在问的不动。
//!
//! 判官那一次判断崩了（panic，施工 LV-41 丁）：用 `catch_unwind` 接住，这一条当判不了（[`Referee::settle`]：点名的接、
//! 别的不接），后台日志记一条 `judge`，线程接着取下一件，排在后面的照常交得出去。
//!
//! 每判一次记一条后台日志 `decided` 的内容见 [`decided`]：弹幕的正文和昵称不在里面。

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use miyu_chat::{Conditions, Kind};
use miyu_ext::Core;
use serde_json::{Value, json};

use crate::desk::Inbox;
use crate::eventlog::EventLog;
use crate::judge::{Call, Outcome, Referee, Unjudged, Weighed};

/// 同时在路上的判官请求最多几个。
pub const BENCH_MAX: usize = 4;
/// 排着等判（还没开始问）的最多几条。
pub const JOBS_MAX: usize = 16;

/// [`Bench::submit`] 的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Submit {
    /// 排上了。
    Queued,
    /// 排上了；排满了，排得最久、还没开始问的那一条（这个序号）拿掉了，不会再问。
    Bumped(u64),
    /// 没排上：关了，或者一个线程都没有、新的又起不来（这一件没人判，由调用的一方当判不了处理）。
    Rejected,
}

/// 要判的一条：序号、拼好的事实、交给判官的人格编号（不带人格的是 `None`）。
#[derive(Debug, Clone)]
pub struct Job {
    /// 这一条在直播会话里的序号。
    pub seq: u64,
    /// 拼好的事实和条件（[`Referee::weigh`] 交回的）。
    pub weighed: Weighed,
    /// 直播会话的人格编号：接弹幕的规矩不带人格、配置里没选人格的是 `None`。
    pub persona: Option<String>,
    /// 判断用的模型（设置 `judge.model`，施工 LV-49 乙）：选了的交给 `model.call` 的 `model`，没选的是 `None`（走旁路请求）。
    pub model: Option<String>,
    /// 思考程度（设置 `judge.effort`，施工 LV-50）：原样交给 `model.call` 的 `effort`；`None` 不交。
    pub effort: Option<String>,
}

/// 判完的一条：序号、成立了的条件、结论、是第几批问判官的线程问的。
#[derive(Debug, Clone)]
pub struct Verdict {
    /// 第几批（施工 LV-48 丁：直播会话被删、重开以后换一批，旧的那一批问回来的不认）。
    pub epoch: u64,
    /// 问的是哪个选好的模型（`judge.model`，施工 LV-49 乙）；走旁路请求的是 `None`。
    pub model: Option<String>,
    /// 这一条在直播会话里的序号。
    pub seq: u64,
    /// 成立了的条件（记日志用）。
    pub conditions: Conditions,
    /// 判官的结论。
    pub outcome: Outcome,
}

#[derive(Default)]
struct State {
    jobs: std::collections::VecDeque<Job>,
    /// 起了还没退出的线程。
    workers: usize,
    /// 其中闲着、等活的。
    idle: usize,
    closed: bool,
}

struct Shared {
    state: Mutex<State>,
    ready: Condvar,
    /// 测试让这几条的判断崩掉（施工 LV-41 验收第 4 条）。
    #[cfg(test)]
    explode: Mutex<std::collections::HashSet<u64>>,
}

fn lock(shared: &Shared) -> MutexGuard<'_, State> {
    shared.state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 问判官的几个线程和排着等判的。丢掉时关上（[`Bench::close`]）。
pub struct Bench {
    shared: Arc<Shared>,
    core: Core,
    referee: Arc<Referee>,
    session: String,
    inbox: Arc<Inbox>,
    log: Arc<EventLog>,
    /// 排着等判的上限：[`JOBS_MAX`]，测试里能改。
    limit: usize,
    /// 第几批：问回来的结论带着它。
    epoch: u64,
}

impl Bench {
    /// 问判官用 `core`、`referee`，直播会话是 `session`，判完的排进 `inbox`（带着第几批 `epoch`），崩了的记进 `log`。
    /// 还没有线程。
    #[must_use]
    pub fn new(
        core: Core,
        referee: Arc<Referee>,
        session: String,
        inbox: Arc<Inbox>,
        log: Arc<EventLog>,
        epoch: u64,
    ) -> Bench {
        Bench {
            shared: Arc::new(Shared {
                state: Mutex::new(State::default()),
                ready: Condvar::new(),
                #[cfg(test)]
                explode: Mutex::new(std::collections::HashSet::new()),
            }),
            core,
            referee,
            session,
            inbox,
            log,
            limit: JOBS_MAX,
            epoch,
        }
    }

    /// 排着等判的上限换成 `limit`（测试用）。
    #[cfg(test)]
    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
    }

    /// 排一件。排满了（[`JOBS_MAX`]）先拿掉排得最久、还没开始问的那一条；排着的比闲着的线程多、还不到 [`BENCH_MAX`] 个
    /// 的，起一个。
    pub fn submit(&self, job: Job) -> Submit {
        let mut state = lock(&self.shared);
        if state.closed {
            return Submit::Rejected;
        }
        let bumped = if state.jobs.len() >= self.limit {
            state.jobs.pop_front().map(|old| old.seq)
        } else {
            None
        };
        state.jobs.push_back(job);
        if state.jobs.len() > state.idle && state.workers < BENCH_MAX {
            let worker = Worker {
                shared: Arc::clone(&self.shared),
                core: self.core.clone(),
                referee: Arc::clone(&self.referee),
                session: self.session.clone(),
                inbox: Arc::clone(&self.inbox),
                log: Arc::clone(&self.log),
                epoch: self.epoch,
            };
            let spawned = std::thread::Builder::new()
                .name("live-judge".into())
                .spawn(move || worker.run());
            match spawned {
                Ok(_) => state.workers += 1,
                Err(_) if state.workers == 0 => {
                    state.jobs.pop_back();
                    return Submit::Rejected;
                }
                // 起不来新的，已经有的线程做完手上的会来取。
                Err(_) => {}
            }
        }
        self.shared.ready.notify_one();
        bumped.map_or(Submit::Queued, Submit::Bumped)
    }

    /// 关上：排着等判的清空，等活的线程退出，正在问的问完以后退出；之后排的不收。
    pub fn close(&self) {
        let mut state = lock(&self.shared);
        state.closed = true;
        state.jobs.clear();
        self.shared.ready.notify_all();
    }

    /// 让序号 `seq` 的那一次判断崩掉（测试用）。
    #[cfg(test)]
    pub fn explode(&self, seq: u64) {
        self.shared
            .explode
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(seq);
    }

    /// 看线程个数的探子（测试用）：记行的那一头退出、[`Bench`] 丢掉以后也看得到。
    #[cfg(test)]
    pub fn probe(&self) -> Probe {
        Probe(Arc::clone(&self.shared))
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        self.close();
    }
}

/// 看线程个数的探子（测试用）。
#[cfg(test)]
pub struct Probe(Arc<Shared>);

#[cfg(test)]
impl Probe {
    /// 起了还没退出的线程有几个。
    pub fn workers(&self) -> usize {
        lock(&self.0).workers
    }
}

/// 一个问判官的线程。
struct Worker {
    shared: Arc<Shared>,
    core: Core,
    referee: Arc<Referee>,
    session: String,
    inbox: Arc<Inbox>,
    log: Arc<EventLog>,
    epoch: u64,
}

impl Worker {
    fn run(self) {
        while let Some(job) = self.next() {
            let call = Call {
                session: &self.session,
                persona: job.persona.as_deref(),
                model: job.model.as_deref(),
                effort: job.effort.as_deref(),
            };
            let judged = catch_unwind(AssertUnwindSafe(|| {
                #[cfg(test)]
                self.explode(job.seq);
                self.referee.judge(&self.core, &call, &job.weighed)
            }));
            let outcome = judged.unwrap_or_else(|_| {
                self.log
                    .note_now("judge", json!({"seq": job.seq, "panicked": true}));
                self.referee
                    .settle(&job.weighed, Err(Unjudged::Refused("panicked".into())))
            });
            self.inbox.verdict(Verdict {
                epoch: self.epoch,
                model: job.model.clone(),
                seq: job.seq,
                conditions: job.weighed.conditions,
                outcome,
            });
        }
    }

    /// 测试注入：这一条在测试的名单里就崩掉。
    #[cfg(test)]
    fn explode(&self, seq: u64) {
        let listed = self
            .shared
            .explode
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&seq);
        assert!(!listed, "the judge blew up on {seq} (injected by a test)");
    }

    /// 取下一件，没有就等；关了是 `None`（这个线程退出，记数减一）。
    fn next(&self) -> Option<Job> {
        let mut state = lock(&self.shared);
        loop {
            if state.closed {
                state.workers -= 1;
                return None;
            }
            if let Some(job) = state.jobs.pop_front() {
                return Some(job);
            }
            state.idle += 1;
            state = self
                .shared
                .ready
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
            state.idle -= 1;
        }
    }
}

/// 条件的写法（日志用）。
fn kind(kind: Kind) -> &'static str {
    match kind {
        Kind::Direct => "direct",
        Kind::Continuation => "continuation",
        Kind::FollowUp => "follow_up",
        Kind::AfterSpeaking => "after_speaking",
        Kind::Moderation => "moderation",
        Kind::Poked => "poked",
        Kind::Sampled => "sampled",
    }
}

/// 判不了的原因的写法（日志用）。
fn unjudged(why: &Unjudged) -> String {
    match why {
        Unjudged::Unreadable(unreadable) => format!("unreadable: {unreadable:?}"),
        Unjudged::Timeout => "timeout".to_string(),
        Unjudged::Refused(code) => format!("refused: {code}"),
        Unjudged::NotAsked => "not_asked".to_string(),
    }
}

/// 后台日志 `decided` 那一条的内容（施工 LV-35 丁第 2 条）：序号、成立了的条件和加分、问了几次、回答的模型、用时、
/// 判官的回答（五维、`should_reply`、`to_bot`、`substance`、`severity`、理由）、算分的每一项、结论；判不了的是原因。
/// 弹幕的正文和昵称不在里面。
#[must_use]
pub fn decided(verdict: &Verdict) -> Value {
    let outcome = &verdict.outcome;
    let conditions: Vec<Value> = verdict
        .conditions
        .hits
        .iter()
        .map(|hit| json!({"kind": kind(hit.kind), "bonus": hit.bonus}))
        .collect();
    let mut out = json!({"seq": verdict.seq, "conditions": conditions, "speak": outcome.speak,
                         "tries": outcome.tries, "model": outcome.model, "millis": outcome.millis});
    match &outcome.judged {
        Ok(judged) => {
            let (answer, score) = (&judged.judgement, &judged.score);
            out["answer"] = json!({"scores": answer.scores, "should_reply": answer.should_reply,
                "to_bot": answer.to_bot, "substance": answer.substance, "severity": answer.severity,
                "reason": answer.reason});
            out["score"] = json!({"raw": score.raw, "adjust": score.adjust, "bonus": score.bonus,
                "lift": score.lift, "threshold": score.threshold, "total": score.total,
                "reply": score.reply});
        }
        Err(why) => out["unjudged"] = unjudged(why).into(),
    }
    out
}

#[cfg(test)]
mod tests;
