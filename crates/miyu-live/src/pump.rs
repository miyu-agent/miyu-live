//! 弹幕的那一头（施工 LV-10 第三节乙第 4、5 步）：从直播间取事件交给筛子，到筛子说的 `deadline` 交 `Tick`，筛出来的
//! 写成一条条排进 [`Inbox`]（记行的那一头在别的线程上做，见 [`crate::desk`]）。
//!
//! 连接的状态（连上、断了、重连）只进日志和 `status`，不进会话。认证被拒（凭据失效）：`status` 里写明，丢掉凭据、照
//! 匿名重新连。筛子丢了什么、开播下播也进日志。
//!
//! 每分钟处理的弹幕（筛子的预算）开着时改了（施工 LV-41 乙）：`Stage` 把新的数放进共用的 [`Pump::budget`]，这一头每转
//! 一圈（最多 200 毫秒）看一次，和筛子现在的不一样就换上（`Sieve::set_plain_budget`），`status` 看 [`Watch::budget`]。
//!
//! 在不在播（施工 LV-64，[`crate::air`]）：连上时房间信息里的在不在播、开播、下播交给共用的 [`Air`]，再排一件
//! [`Signal::Air`] 叫醒记行的那一头（交场景、关场景是它做）。此刻不该交着的时候，弹幕、礼物、醒目留言、上舰不进
//! 筛子，筛子已经放出来的行也不排进去，都记进 [`Watch::off_air`]；进场、关注、分享、人数这些照旧只进筛子记数。

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use live_bili::Credentials;
use live_event::{Connection, Disconnect, Event};
use live_sieve::{Input, Output, Reason, Sieve};
use serde_json::json;

use crate::air::{Air, Heard};
use crate::clock::Clock;
use crate::desk::{Inbox, Signal};
use crate::eventlog::EventLog;
use crate::lines;
use crate::source::{Opener, Source};
use crate::traffic::{self, Incoming};

/// 没有到点的事时，最多等多久看一次叫停。
const IDLE: Duration = Duration::from_millis(200);

/// 弹幕连接的状态（`status` 用）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Link {
    /// 连着，还没认证成功。
    #[default]
    Connecting,
    /// 连上了。
    Connected,
    /// 断了，`retry_in_ms` 以后重连；`why` 是原因（不带凭据）。
    Retrying {
        /// 原因。
        why: String,
        /// 多久以后。
        retry_in_ms: u64,
    },
    /// 不会再有事件了（回放完了）。
    Ended,
}

/// 两头共用的状态。
#[derive(Debug, Default, Clone)]
pub struct Watch {
    /// 连接。
    pub link: Link,
    /// 带着凭据连的。
    pub logged_in: bool,
    /// 凭据被拒了，已经改成匿名。
    pub rejected: bool,
    /// 筛子的记数。
    pub sieve: live_sieve::Stats,
    /// 连接交来的事件各有多少条。
    pub incoming: Incoming,
    /// 对话引擎推来的「带了禁词、没念」的句子（`withheld`）有几句。
    pub withheld: u64,
    /// 对话引擎推来的「等太久、没轮到」（`dropped`，`why` 是 `late`）有几条（施工 LV-71）。
    pub engine_late: u64,
    /// 判断了几次、要接几次、引擎排满没交出去几条（施工 LV-35 戊；记行的那一头写）。
    pub replies: traffic::Replies,
    /// 筛子现在生效的每分钟处理的弹幕（施工 LV-41 乙；弹幕的那一头写）。
    pub budget: u64,
    /// 选的判断用的模型用不了（施工 LV-49 乙；记行的那一头写）：模型和核心回的码。
    pub judge_model_gone: Option<(String, String)>,
    /// 没在播（不该把直播会话交给引擎）的时候来的弹幕、礼物、醒目留言、上舰，和筛子放出来、没排进去（记行的那一头
    /// 没记进会话）的行（施工 LV-64；两头都写）。
    pub off_air: u64,
}

fn reason(reason: Reason) -> &'static str {
    match reason {
        Reason::Banned => "banned",
        Reason::Emoticon => "emoticon",
        Reason::Empty => "empty",
        Reason::Echo => "echo",
        Reason::PoolFull => "pool_full",
        Reason::PoolExpired => "pool_expired",
    }
}

/// 弹幕的那一头。
pub struct Pump {
    room: u64,
    source: Box<dyn Source>,
    opener: Arc<dyn Opener>,
    sieve: Sieve,
    inbox: Arc<Inbox>,
    log: Arc<EventLog>,
    clock: Arc<dyn Clock>,
    watch: Arc<Mutex<Watch>>,
    /// 下一条流量记录的时刻。
    report_at: u64,
    /// 要的每分钟处理的弹幕（`Stage` 写，这一头照它换筛子的预算）。
    budget: Arc<AtomicU64>,
    /// 在不在播（和 `Stage`、记行的那一头共用）。
    air: Arc<Mutex<Air>>,
}

impl Pump {
    /// 连着 `room` 的 `source`（`logged_in` 说带没带凭据），筛出来的排进 `inbox`。
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        room: u64,
        source: Box<dyn Source>,
        opener: Arc<dyn Opener>,
        mut sieve: Sieve,
        inbox: Arc<Inbox>,
        log: Arc<EventLog>,
        clock: Arc<dyn Clock>,
        watch: Arc<Mutex<Watch>>,
    ) -> Pump {
        sieve.trace(true);
        let report_at = clock.now_ms() + traffic::EVERY_MS;
        let per_minute = sieve.config().plain.per_minute;
        watch.lock().unwrap_or_else(PoisonError::into_inner).budget = per_minute;
        Pump {
            room,
            source,
            opener,
            sieve,
            inbox,
            log,
            clock,
            watch,
            report_at,
            budget: Arc::new(AtomicU64::new(per_minute)),
            air: Arc::new(Mutex::new(Air::forced())),
        }
    }

    /// 在不在播照 `air`（`Stage` 造的，和记行的那一头共用）；没给的当成人手动开的（一直交着）。
    #[must_use]
    pub fn air(mut self, air: Arc<Mutex<Air>>) -> Pump {
        self.air = air;
        self
    }

    /// 此刻 `now` 该不该把直播会话交给引擎（弹幕、礼物照它进不进筛子）。
    fn on_air(&self, now: u64) -> bool {
        self.air
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .wanted(now)
    }

    /// 平台说了在不在播：记进共用的 [`Air`]，叫醒记行的那一头。
    fn heard(&self, now: u64, heard: Heard) {
        self.air
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .heard(now, heard);
        self.inbox.signal(Signal::Air);
    }

    /// 照 `wanted` 换筛子的预算（`Stage` 往里写新的数）。
    #[must_use]
    pub fn budget(mut self, wanted: Arc<AtomicU64>) -> Pump {
        self.budget = wanted;
        self
    }

    /// 要的预算和筛子现在的不一样（大于 0）：在 `now` 换上，到点的事照旧的数先处理完；后台日志记一条 `budget`。
    pub fn rebudget(&mut self, now: u64) {
        let wanted = self.budget.load(Ordering::SeqCst);
        if wanted == 0 || wanted == self.sieve.config().plain.per_minute {
            return;
        }
        let out = self.sieve.set_plain_budget(now, wanted);
        self.deliver(out);
        self.watch().budget = wanted;
        self.log.note(
            self.clock.unix_ms(),
            "budget",
            json!({"per_minute": wanted}),
        );
    }

    fn watch(&self) -> std::sync::MutexGuard<'_, Watch> {
        self.watch.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 一直做到 `stop`（或者不会再有事件）。
    pub fn run(mut self, stop: &AtomicBool) {
        while !stop.load(Ordering::SeqCst) {
            self.rebudget(self.clock.now_ms());
            let now = self.clock.now_ms();
            let wait = self.sieve.deadline().map_or(IDLE, |at| {
                Duration::from_millis(at.saturating_sub(now)).min(IDLE)
            });
            match self.source.recv(wait) {
                Some(event) => self.event(self.clock.now_ms(), event),
                None if self.source.finished() => {
                    self.watch().link = Link::Ended;
                    self.log.note(
                        self.clock.unix_ms(),
                        "connection",
                        json!({"state": "ended"}),
                    );
                    break;
                }
                None => {}
            }
            self.due(self.clock.now_ms());
        }
    }

    /// 来了一个事件。没在播的时候，弹幕、礼物、醒目留言、上舰只记数（[`Watch::off_air`]），不进筛子。
    pub fn event(&mut self, now: u64, event: Event) {
        self.watch().incoming.count(&event);
        match &event {
            Event::Connection(connection) => self.connection(now, connection),
            Event::LiveStart => self.heard(now, Heard::Live),
            Event::LiveEnd => self.heard(now, Heard::Off),
            Event::Chat(_) | Event::Gift(_) | Event::SuperChat(_) | Event::Membership(_)
                if !self.on_air(now) =>
            {
                self.watch().off_air += 1;
                return;
            }
            _ => {}
        }
        let out = self.sieve.handle(now, Input::Event(event));
        self.deliver(out);
    }

    /// 到点的事：交 `Tick` 直到 `deadline` 在 `now` 以后；到了一分钟记一条流量。
    pub fn due(&mut self, now: u64) {
        while let Some(at) = self.sieve.deadline().filter(|at| *at <= now) {
            let out = self.sieve.handle(at, Input::Tick);
            self.deliver(out);
        }
        if now >= self.report_at {
            // 晚叫了几分钟也只记一条，下一条从现在起再等一分钟。
            self.report_at = now + traffic::EVERY_MS;
            let watch = self.watch().clone();
            self.log
                .note(self.clock.unix_ms(), "traffic", traffic::json(&watch));
        }
    }

    fn deliver(&mut self, out: Vec<Output>) {
        let at = self.clock.unix_ms();
        let on_air = self.on_air(self.clock.now_ms());
        for output in out {
            match lines::entry(&output) {
                Some(entry) if on_air => self.inbox.push(entry),
                Some(_) => self.watch().off_air += 1,
                None => self
                    .log
                    .note(at, "live", json!({"output": format!("{output:?}")})),
            }
        }
        for dropped in self.sieve.take_dropped() {
            self.log.note(
                at,
                "dropped",
                json!({"reason": reason(dropped.reason), "text": dropped.text}),
            );
        }
        self.watch().sieve = self.sieve.stats();
    }

    fn connection(&mut self, now: u64, connection: &Connection) {
        let at = self.clock.unix_ms();
        match connection {
            Connection::Connected { room_id, live } => {
                self.log.note(
                    at,
                    "connection",
                    json!({"state": "connected", "room_id": room_id, "live": live}),
                );
                self.watch().link = Link::Connected;
                self.heard(now, Heard::from_room(*live));
            }
            Connection::Disconnected {
                reason,
                retry_in_ms,
            } => {
                let why = format!("{reason:?}");
                self.log.note(
                    at,
                    "connection",
                    json!({"state": "disconnected", "why": why, "retry_in_ms": retry_in_ms}),
                );
                self.watch().link = Link::Retrying {
                    why,
                    retry_in_ms: *retry_in_ms,
                };
                if matches!(reason, Disconnect::AuthRejected(_)) && self.watch().logged_in {
                    self.anonymous();
                }
            }
        }
    }

    /// 凭据失效：丢掉凭据、照匿名重新连。
    fn anonymous(&mut self) {
        let no_credentials: Option<Credentials> = None;
        match self.opener.open(self.room, no_credentials) {
            Ok(source) => {
                self.source = source;
                let mut watch = self.watch();
                watch.logged_in = false;
                watch.rejected = true;
                watch.link = Link::Connecting;
            }
            Err(why) => self.log.note(
                self.clock.unix_ms(),
                "connection",
                json!({"state": "reopen_failed", "why": why}),
            ),
        }
        self.log.note(
            self.clock.unix_ms(),
            "connection",
            json!({"state": "anonymous"}),
        );
    }
}

#[cfg(test)]
pub mod tests;
