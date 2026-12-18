//! 记行的那一头照在不在播交场景、关场景（施工 LV-64，[`crate::air`]）：每转一圈先问一次共用的 [`crate::air::Air`]，要做
//! 的交给 [`crate::stage::Reopen::air`]（拿先后的锁、调核心）。正在处理的那一条处理完才轮到这里。
//!
//! 关了场景（下播）以后：排着等判的、照先后等着交的丢掉、记进 [`super::Tally::stale`]（同重开时的做法）；换一批问判官的
//! 线程，代数加一（旧的那一批问回来的结论在 `verdict` 里不认）；后台日志记一条 `off_air`（丢了几条）。之后来的行在
//! `handle` 里不记、记数。交不成、关掉了的：排队已经关了，这个线程自己退出。

use std::sync::Arc;

use serde_json::json;

use super::{Desk, lock};
use crate::air::Plan;
use crate::bench::Bench;
use crate::stage::Handed;

impl Desk {
    /// 照在不在播交、关场景。没有重开的办法的（只有测试里直接造的）不管。
    pub(super) fn air_tick(&mut self) {
        let Some(reopen) = self.reopen.as_ref() else {
            return;
        };
        let now = self.clock.now_ms();
        if lock(&self.air).plan(now) == Plan::Nothing {
            return;
        }
        let done = reopen.air(&self.core, &self.inbox, &self.venue, &self.banned, now);
        if done == Handed::Off {
            self.drop_waiting();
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
