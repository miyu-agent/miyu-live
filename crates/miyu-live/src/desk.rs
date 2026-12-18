//! 记行的那一头（施工 LV-10 第三节乙）：筛子出来的每一条，`session.send` 记成旁听（`venue.ambient: true`，`venue.name`
//! 是昵称，`venue.msg` 是唯一的编号），拿到序号以后告诉引擎（`conversation.write`）。
//!
//! 不付费的观众弹幕和摘要（[`Entry::judged`]）记进会话以后先照接弹幕的规矩（[`Rules`]，施工 LV-35 丁）判接不接：都接的
//! 直接算要接；由模型判断的，点名叫 AI 的在规矩说「点名的直接接」时也直接算要接，别的一条问一次判官（[`Bench`]，几条
//! 同时问）。要接的照记进会话的先后告诉引擎（[`Lineup`]）：前面的还没判完，后面判完了的等着。付费的、主播和房管的
//! 弹幕记进会话以后马上告诉引擎，不排在这个先后里。
//!
//! 它在自己的线程上照先后做，和弹幕的那一头隔着一个 [`Inbox`]：`session.send` 慢的时候，事件照样进筛子（筛子自己有
//! 预算，会丢该丢的），这边排着；排满了丢最旧的不付费的一条，记数。判官的结论、引擎推来的事件、推来的新规矩也排进
//! [`Inbox`]，`session.send` 和 `conversation.write` 只在这一个线程上调。
//!
//! 交给引擎的每一条都带这一条记进会话时的 `venue.msg`、`as.external`（`msg`、`external`，施工 LV-41 戊，引擎分叉支线时
//! 用）。记进会话的每一条也记下序号是谁发的（[`Senders`]），引擎的 `round` 带了 `seqs` 时拿它填判官的 `Turn.to`。
//! 问判官排满了（[`crate::bench::JOBS_MAX`]）拿掉的那一条当没看到：照先后的模块里记成不接，流量里记一个 `late`。
//!
//! `session.send` 回 `session_not_found`（直播会话被删了，施工 LV-48 丁）：照 `on` 的同一条路重开（`gone.rs`，
//! [`crate::stage::Reopen`]），这一条在新的会话里重记一次；排着等判的、照先后等着交的（序号是旧会话的）都丢掉、记数，
//! 换一批问判官的线程（代数加一），旧的那一批问回来的结论不认。
//!
//! `conversation.write` 回 `no_scene`（对话引擎的宿主重启了，场景没有了）：重新交场景（带着同一份禁词）、报插件，这一条
//! 重发一次。回 `busy`（引擎那边还没播的回答排满了）：这一条不重发，当成没看到，记数。
//!
//! 在不在播（施工 LV-64）：每转一圈照共用的 [`Air`] 交场景、关场景（`air.rs`）；场景没交的时候来的行不记进会话、不问
//! 判官、不交给引擎，记进流量的 `off_air`。

mod air;
mod gone;
mod inbox;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use miyu_ext::Core;
use serde_json::{Value, json};

use crate::air::Air;
use crate::bench::{self, Bench, Job, Submit, Verdict};
use crate::clock::Clock;
use crate::eventlog::EventLog;
use crate::judge::{Batch, Referee, Row, Unjudged};
use crate::lines::{Entry, Kind};
use crate::lineup::Lineup;
use crate::pump::Watch;
use crate::reply::{Judge, Rules};
use crate::scene::{self, Venue};
use crate::stage::Reopen;
use crate::turns::{Senders, Turns};

pub use inbox::{Inbox, Next, Signal};

/// 没有事的时候多久看一次关了没有。
pub const WAIT: Duration = Duration::from_millis(500);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 记了多少、失败多少（`status` 用）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Tally {
    /// 记进会话并且告诉了引擎的（要判的，判下来要接、告诉成了才算）。
    pub written: u64,
    /// 记进会话失败的。
    pub send_failed: u64,
    /// 告诉引擎失败的（重交场景以后也不成的；引擎排满的不算，记在流量里）。
    pub write_failed: u64,
    /// 重交场景的次数。
    pub rescened: u64,
    /// 直播会话被删了、重开时丢掉的（排着等判的、照先后等着交的，施工 LV-48 丁）；下播关场景时丢掉的也记在这里（施工 LV-64）。
    pub stale: u64,
}

/// `conversation.write` 的结果。
enum Sent {
    Done,
    /// 引擎回 `busy`：还没播的回答排满了。
    Busy,
    Failed,
}

/// 照先后调核心的那一个。
pub struct Desk {
    core: Core,
    venue: Venue,
    log: Arc<EventLog>,
    tally: Arc<Mutex<Tally>>,
    /// 判官的「此刻」、引擎事件没带时刻时的时刻（Unix 毫秒）。
    clock: Arc<dyn Clock>,
    /// 平台消息编号的前缀（起来的时刻）和序号。
    stamp: u64,
    sent: u64,
    /// 重交场景时带的禁词（同 `on` 时交的）。
    banned: Vec<String>,
    /// 判断、引擎排满的记数写进这里的流量。
    watch: Arc<Mutex<Watch>>,
    /// 排着的（判官的结论也排回这里）。
    inbox: Arc<Inbox>,
    /// 接弹幕的规矩：对之后记进会话的弹幕生效。
    rules: Rules,
    /// 直播会话的人格编号（配置里选的；空的是没选）。
    persona: String,
    referee: Arc<Referee>,
    /// 问判官的线程（要问时才起），判完的排回 `inbox`。
    bench: Bench,
    /// 要判的几条：判完要接的照先后交出去。
    lineup: Lineup<Value>,
    /// AI 最近说了的几轮（判官的条件用）。
    turns: Turns,
    /// 最近记进会话的几条是谁发的（填 `Turn.to` 用）。
    senders: Senders,
    /// 直播会话被删了时怎么重开（`on` 造的；没有的照旧记成「记不进」）。
    reopen: Option<Reopen>,
    /// 问判官的线程是第几批：重开、下播一次加一，旧的那一批问回来的结论不认。
    epoch: u64,
    /// 在不在播、场景交了没有（`on` 造的，和弹幕的那一头共用；没给的当成人手动开的，一直交着）。
    air: Arc<Mutex<Air>>,
}

impl Desk {
    /// 平台消息编号的前缀是起来时 `clock` 的 Unix 毫秒（同一个会话里不重复就行）。判官用 `referee`；接弹幕的规矩照
    /// 默认，排队的、流量都是自己新的；要和别处共用的用 [`Desk::inbox`]、[`Desk::watch`] 换掉。
    #[must_use]
    pub fn new(
        core: Core,
        venue: Venue,
        log: Arc<EventLog>,
        tally: Arc<Mutex<Tally>>,
        clock: Arc<dyn Clock>,
        referee: Arc<Referee>,
    ) -> Desk {
        let inbox = Arc::new(Inbox::default());
        let bench = Bench::new(
            core.clone(),
            Arc::clone(&referee),
            venue.session.clone(),
            Arc::clone(&inbox),
            Arc::clone(&log),
            0,
        );
        Desk {
            core,
            venue,
            log,
            tally,
            stamp: clock.unix_ms(),
            clock,
            sent: 0,
            banned: Vec::new(),
            watch: Arc::new(Mutex::new(Watch::default())),
            inbox,
            rules: Rules::default(),
            persona: String::new(),
            referee,
            bench,
            lineup: Lineup::default(),
            turns: Turns::default(),
            senders: Senders::default(),
            reopen: None,
            epoch: 0,
            air: Arc::new(Mutex::new(Air::forced())),
        }
    }

    /// 在不在播照 `air`（施工 LV-64）。
    #[must_use]
    pub fn air(mut self, air: Arc<Mutex<Air>>) -> Desk {
        self.air = air;
        self
    }

    /// 直播会话被删了时照它重开（施工 LV-48 丁）。
    #[must_use]
    pub fn reopen(mut self, reopen: Reopen) -> Desk {
        self.reopen = Some(reopen);
        self
    }

    /// 重交场景时带上禁词（`on` 时交给引擎的那一份）。
    #[must_use]
    pub fn banned(mut self, words: Vec<String>) -> Desk {
        self.banned = words;
        self
    }

    /// 判断、引擎排满的记数写进这个流量（`on` 造的，弹幕的那一头也写它）。
    #[must_use]
    pub fn watch(mut self, watch: Arc<Mutex<Watch>>) -> Desk {
        self.watch = watch;
        self
    }

    /// 从这个排队取（`on` 造的，弹幕的那一头往里放）；判官的结论也排回它。
    #[must_use]
    pub fn inbox(mut self, inbox: Arc<Inbox>) -> Desk {
        self.bench = Bench::new(
            self.core.clone(),
            Arc::clone(&self.referee),
            self.venue.session.clone(),
            Arc::clone(&inbox),
            Arc::clone(&self.log),
            self.epoch,
        );
        self.inbox = inbox;
        self
    }

    /// 接弹幕的规矩和直播会话的人格编号（配置里选的，空的是没选）。
    #[must_use]
    pub fn rules(mut self, rules: Rules, persona: String) -> Desk {
        self.rules = rules;
        self.persona = persona;
        self
    }

    /// 一样样做，直到排队关了；关了以后排着等判的清空、问判官的线程收掉（见 [`crate::bench`]）。
    pub fn run(mut self) {
        let inbox = Arc::clone(&self.inbox);
        loop {
            self.air_tick();
            match inbox.next(WAIT) {
                Next::Closed => break,
                Next::Entry(entry) => self.handle(&entry),
                Next::Verdict(verdict) => self.verdict(&verdict),
                Next::Signal(signal) => self.signal(&signal),
                Next::Idle => {}
            }
            if inbox.is_closed() {
                break;
            }
        }
        self.stop();
    }

    /// 停下：要判的都不要了，问判官的线程收掉。
    fn stop(&mut self) {
        self.lineup.clear();
        self.bench.close();
    }

    /// 引擎推来的一批事件记进最近的几轮；推来的新规矩换上。
    pub fn signal(&mut self, signal: &Signal) {
        match signal {
            Signal::Engine(events) => {
                let now = self.clock.unix_ms();
                for event in events {
                    self.turns.note(event, now, &self.senders);
                }
            }
            Signal::Rules(rules) => {
                if rules.model != self.rules.model {
                    lock(&self.watch).judge_model_gone = None;
                }
                self.rules = rules.clone();
            }
            Signal::Gone(session) => {
                if *session == self.venue.session {
                    self.gone();
                }
            }
            // 交、关场景在每一圈的开头做（`air.rs`）。
            Signal::Air => {}
        }
    }

    fn count(&self, change: impl FnOnce(&mut Tally)) {
        change(&mut lock(&self.tally));
    }

    fn refused(&self, method: &str, error: &miyu_ext::CoreError) {
        self.log.note_now(
            "core",
            json!({"method": method, "code": scene::code(error), "message": error.message}),
        );
    }

    /// 记一条；要判的照规矩判（判完要接的照先后告诉引擎），别的马上告诉引擎。
    pub fn handle(&mut self, entry: &Entry) {
        if !lock(&self.air).is_handed() {
            lock(&self.watch).off_air += 1;
            return;
        }
        self.sent += 1;
        let msg = format!("{}-{}", self.stamp, self.sent);
        let mut venue = json!({"msg": msg, "ambient": true});
        if !entry.name.is_empty() {
            venue["name"] = entry.name.clone().into();
        }
        let seq = self.send(entry, &venue);
        let Some(seq) = seq else {
            self.count(|tally| tally.send_failed += 1);
            return;
        };
        self.senders.remember(seq, &entry.external);
        let mut write = json!({"seq": seq, "from": entry.from(), "text": entry.text,
                               "kind": entry.kind.as_str(), "msg": msg, "external": entry.external});
        if entry.kind == Kind::Paid {
            write["words"] = entry.words.clone().into();
        }
        if !entry.judged {
            self.tell(&write);
            return;
        }
        self.lineup.note(seq, write);
        let named = entry.kind == Kind::Named;
        match self.rules.judge {
            Judge::All => self.settled(seq, true),
            Judge::Model if named && !self.rules.named => self.settled(seq, true),
            Judge::Model => self.ask(seq, entry, named),
        }
    }

    /// 问判官这一条：拼好事实交给问判官的线程。拼不成（编号不合写法）、排不上的，当判不了：点名的接，别的不接。
    fn ask(&mut self, seq: u64, entry: &Entry, named: bool) {
        // 只叫了名字、没说别的：筛子不交这一格，不猜，当说了别的。
        let row = Row {
            seq,
            sender: entry.external.clone(),
            named,
            hollow: false,
        };
        let turns = self.turns.list();
        let batch = Batch {
            venue: &self.venue.id,
            rows: std::slice::from_ref(&row),
            turns: &turns,
            now: self.clock.unix_ms(),
        };
        let weighed = match self.referee.weigh(&batch) {
            Ok(weighed) => weighed,
            Err(bad) => {
                self.log.note(
                    self.clock.unix_ms(),
                    "decided",
                    json!({"seq": seq, "speak": named, "unjudged": format!("bad batch: {bad:?}")}),
                );
                self.settled(seq, named);
                return;
            }
        };
        let persona = Some(self.persona.clone()).filter(|id| self.rules.persona && !id.is_empty());
        let job = Job {
            seq,
            weighed: weighed.clone(),
            persona,
            model: self.rules.model.clone(),
            effort: self.rules.effort.clone(),
        };
        let submitted = self.bench.submit(job);
        if let Submit::Bumped(late) = submitted {
            self.late(late);
        }
        if submitted == Submit::Rejected {
            let outcome = self
                .referee
                .settle(&weighed, Err(Unjudged::Refused("no_thread".into())));
            self.verdict(&Verdict {
                epoch: self.epoch,
                model: self.rules.model.clone(),
                seq,
                conditions: weighed.conditions,
                outcome,
            });
        }
    }

    /// 排满了拿掉的那一条（序号 `seq`）：当没看到，照先后的模块里记成不接（不挡后面的），流量里记一个 `late`，后台日志
    /// 记一条。
    fn late(&mut self, seq: u64) {
        lock(&self.watch).replies.late += 1;
        self.log
            .note(self.clock.unix_ms(), "late", json!({"seq": seq}));
        self.settled(seq, false);
    }

    /// 判官的结论：记数、记一条 `decided`，照先后告诉引擎。
    fn verdict(&mut self, verdict: &Verdict) {
        // 重开以前那一批问判官的线程问回来的：序号是旧会话的，不认（施工 LV-48 丁）。
        if verdict.epoch != self.epoch {
            return;
        }
        {
            let mut watch = lock(&self.watch);
            watch.replies.judged += 1;
            if verdict.outcome.speak {
                watch.replies.accepted += 1;
            }
        }
        self.log
            .note(self.clock.unix_ms(), "decided", bench::decided(verdict));
        self.model_state(verdict);
        self.settled(verdict.seq, verdict.outcome.speak);
    }

    /// 选了判断用的模型时（施工 LV-49 乙）：核心回它用不了（`unknown_model`：没有这个模型、供应商、池；`no_model`：取不到
    /// 密钥）的，这一条已经照判不了处理了，另记一条后台日志 `judge_model`，`status` 写明；之后判成了一次就不再说。不退回别的
    /// 模型。没选模型（走旁路请求）的不管。
    fn model_state(&self, verdict: &Verdict) {
        let Some(model) = &verdict.model else {
            return;
        };
        match &verdict.outcome.judged {
            Err(Unjudged::Refused(code)) if code == "unknown_model" || code == "no_model" => {
                self.log.note(
                    self.clock.unix_ms(),
                    "judge_model",
                    json!({"seq": verdict.seq, "model": model, "code": code}),
                );
                lock(&self.watch).judge_model_gone = Some((model.clone(), code.clone()));
            }
            Ok(_) => lock(&self.watch).judge_model_gone = None,
            Err(_) => {}
        }
    }

    /// 序号 `seq` 的这一条判完了：现在可以交的照先后告诉引擎。直播关了的不再告诉。
    fn settled(&mut self, seq: u64, accept: bool) {
        for write in self.lineup.settle(seq, accept) {
            if self.inbox.is_closed() {
                return;
            }
            self.tell(&write);
        }
    }

    /// 告诉引擎一行，记数。
    fn tell(&self, write: &Value) {
        match self.write(write) {
            Sent::Done => self.count(|tally| tally.written += 1),
            Sent::Busy => lock(&self.watch).replies.busy += 1,
            Sent::Failed => self.count(|tally| tally.write_failed += 1),
        }
    }

    /// `conversation.write`；`no_scene` 时重交场景、重发一次；`busy` 不重发。
    fn write(&self, params: &Value) -> Sent {
        let Err(error) = scene::engine(&self.core, "write", params) else {
            return Sent::Done;
        };
        self.refused("conversation.write", &error);
        match scene::code(&error).as_str() {
            "busy" => return Sent::Busy,
            "no_scene" => {}
            _ => return Sent::Failed,
        }
        self.count(|tally| tally.rescened += 1);
        if let Err((why, _)) = scene::hand_over(&self.core, &self.venue, &self.banned) {
            self.log
                .note_now("rescene", json!({"error": format!("{why:?}")}));
            return Sent::Failed;
        }
        match scene::engine(&self.core, "write", params) {
            Ok(_) => Sent::Done,
            Err(error) => {
                self.refused("conversation.write", &error);
                if scene::code(&error) == "busy" {
                    Sent::Busy
                } else {
                    Sent::Failed
                }
            }
        }
    }

    /// 问判官的线程的探子（测试用）。
    #[cfg(test)]
    pub fn probe(&self) -> bench::Probe {
        self.bench.probe()
    }

    /// 排着等判的上限换成 `limit`（测试用）。
    #[cfg(test)]
    #[must_use]
    pub fn queue_limit(mut self, limit: usize) -> Desk {
        self.bench.set_limit(limit);
        self
    }

    /// 让序号 `seq` 的那一次判断崩掉（测试用）。
    #[cfg(test)]
    pub fn explode(&self, seq: u64) {
        self.bench.explode(seq);
    }

    /// 排着的（测试用）。
    #[cfg(test)]
    pub fn queue(&self) -> Arc<Inbox> {
        Arc::clone(&self.inbox)
    }
}

#[cfg(test)]
mod tests;
