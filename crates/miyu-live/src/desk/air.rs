//! 记行的那一头照在不在播交场景、关场景（施工 LV-64，[`crate::air`]）：每转一圈先问一次共用的 [`crate::air::Air`]，要做
//! 的交给 [`crate::stage::Reopen::air`]（拿先后的锁、调核心）。正在处理的那一条处理完才轮到这里。
//!
//! 关了场景（下播）以后：排着等判的、照先后等着交的丢掉、记进 [`super::Tally::stale`]（同重开时的做法）；换一批问判官的
//! 线程，代数加一（旧的那一批问回来的结论在 `verdict` 里不认）；后台日志记一条 `off_air`（丢了几条）。之后来的行在
//! `handle` 里不记、记数。交不成、关掉了的：排队已经关了，这个线程自己退出。
//!
//! 直播会话第一次设上下文上限以前先压一次（施工 LV-74，[`crate::cap`]）：每转一圈到了时候探一次压完没有；要交的时候还没
//! 压完的先不交，这当中来的行留在排队里（[`super::Inbox::next`] 的 `hold`）。

use std::sync::Arc;

use serde_json::json;

use super::{Desk, GONE, lock};
use crate::air::Plan;
use crate::bench::Bench;
use crate::scene::{self, Refused};
use crate::stage::{Handed, OnError};

impl Desk {
    /// 照在不在播交、关场景。没有重开的办法的（只有测试里直接造的）不管。
    pub(super) fn air_tick(&mut self) {
        let Some(reopen) = self.reopen.as_ref() else {
            return;
        };
        let now = self.clock.now_ms();
        let plan = lock(&self.air).plan(now);
        // 会话还在压（施工 LV-74）：先不交，来的行留在排队里，交了再记。
        let ready = reopen.ready(&self.core, &self.venue.session, plan == Plan::Hand);
        self.holding = plan == Plan::Hand && !ready;
        if plan == Plan::Nothing || self.holding {
            return;
        }
        let lost = lock(&self.air).is_lost();
        match reopen.air(&self.core, &self.inbox, &self.venue, &self.banned, now) {
            Handed::On if lost => self.count(|tally| tally.rescened += 1),
            Handed::Off => self.drop_waiting(),
            Handed::Gone => self.hand_reopened(now),
            Handed::On | Handed::Nothing | Handed::Stopped => {}
        }
    }

    /// 要交的时候直播会话没有了（被删了，施工 LV-67）：重开，把新的交过去。新的也说没有的不接着开，隔一会儿再试。
    fn hand_reopened(&mut self, now: u64) {
        if !self.gone() {
            return;
        }
        let Some(reopen) = self.reopen.as_ref() else {
            return;
        };
        let again = reopen.air(&self.core, &self.inbox, &self.venue, &self.banned, now);
        if again == Handed::Gone {
            let why = Refused::Core {
                method: "conversation.scene".into(),
                code: GONE.into(),
                message: String::new(),
            };
            reopen.put_off(&self.air, now, why);
        }
    }

    /// `conversation.write` 回了 `no_scene`（引擎重启过，场景没有了）：重交一次，交成了是 `true`。交不成的照丢了场景的节奏再
    /// 试（施工 LV-67）；已经在照那个节奏等着的不另试，来一条弹幕试一次就成了刷。
    pub(super) fn hand_again(&self) -> bool {
        if lock(&self.air).is_lost() {
            return false;
        }
        self.count(|tally| tally.rescened += 1);
        match scene::hand_over(&self.core, &self.venue, &self.banned) {
            Ok(_) => {
                lock(&self.air).set_handed(true);
                true
            }
            Err((why, handed)) => {
                self.log
                    .note_now("rescene", json!({"error": format!("{why:?}")}));
                if handed {
                    let _ = scene::close(&self.core, &self.venue);
                }
                let mut air = lock(&self.air);
                let lost = air.handed_time().is_some_and(|time| air.lose(time));
                // 会话没有了的不等：下一圈就去重开。
                if lost && !scene::session_gone(&why) {
                    let _ = air.not_handed(self.clock.now_ms(), OnError::Refused(why));
                }
                false
            }
        }
    }

    /// 下播关了场景：排着等判的、等着交的丢掉、记数，换一批问判官的线程。
    fn drop_waiting(&mut self) {
        let dropped = u64::try_from(self.lineup.len()).unwrap_or(u64::MAX);
        self.lineup.clear();
        self.bench.close();
        self.epoch += 1;
        self.bench = Bench::new(
            self.core.clone(),
            Arc::clone(&self.referee),
            self.venue.session.clone(),
            Arc::clone(&self.inbox),
            Arc::clone(&self.log),
            self.epoch,
        );
        lock(&self.tally).stale += dropped;
        self.log.note(
            self.clock.unix_ms(),
            "off_air",
            json!({"session": self.venue.session, "dropped": dropped}),
        );
    }
}
