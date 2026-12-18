//! 记行的那一头碰到直播会话没有了（施工 LV-48 丁）：`session.send` 回 `session_not_found` 时重开（[`Reopen`]）、这一条在
//! 新的会话里重记一次；`session.configure` 回它时，`Stage` 排进来一件 [`super::Signal::Gone`]，这里同样重开。
//!
//! 重开了以后：排着等判的、照先后等着交的都是旧会话的序号，丢掉、记进 [`super::Tally::stale`]；换一批问判官的线程，
//! 代数加一（旧的那一批问回来的结论在 `verdict` 里不认）；序号到人的对照清空；后台日志记一条 `reopened`（旧的、新的会话
//! 编号，丢了几条）。重开不成的（关掉了）：这一条照旧记成「记不进」，之后排队关了，这个线程自己退出。

use std::sync::Arc;

use serde_json::{Value, json};

use super::{Desk, lock};
use crate::bench::Bench;
use crate::lines::Entry;
use crate::stage::{Reopen, Reopened};
use crate::turns::Senders;

/// 会话没有了的原因码（核心 `docs/zh/reference/sessions.md`：删掉的会话也回它）。
pub const GONE: &str = "session_not_found";

impl Desk {
    /// 把 `entry` 记进会话（`venue` 是 `venue` 那一格），交回序号；会话没有了的重开一次、在新的会话里再记一次。记不进的
    /// 是 `None`（调用的一方记数）。
    pub(super) fn send(&mut self, entry: &Entry, venue: &Value) -> Option<u64> {
        for attempt in 0..2 {
            let params = json!({"session": self.venue.session, "text": entry.text,
                                "as": {"external": entry.external}, "venue": venue});
            match self.core.call("session.send", params) {
                Ok(answer) => return answer["events"][0].as_u64(),
                Err(error) => {
                    self.refused("session.send", &error);
                    let gone = crate::scene::code(&error) == GONE;
                    if !gone || attempt > 0 || !self.gone() {
                        return None;
                    }
                }
            }
        }
        None
    }

    /// 直播会话没有了：重开。重开了交回 `true`（之后用新的会话），关掉了、没有重开的办法的是 `false`。
    pub(super) fn gone(&mut self) -> bool {
        let Some(reopen) = self.reopen.as_ref() else {
            return false;
        };
        let old = self.venue.session.clone();
        match Reopen::run(reopen, &self.core, &self.inbox, &old) {
            Reopened::New(venue) => {
                let dropped = u64::try_from(self.lineup.len()).unwrap_or(u64::MAX);
                self.lineup.clear();
                self.bench.close();
                self.epoch += 1;
                self.bench = Bench::new(
                    self.core.clone(),
                    Arc::clone(&self.referee),
                    venue.session.clone(),
                    Arc::clone(&self.inbox),
                    Arc::clone(&self.log),
                    self.epoch,
                );
                self.senders = Senders::default();
                lock(&self.tally).stale += dropped;
                self.log.note(
                    self.clock.unix_ms(),
                    "reopened",
                    json!({"old": old, "new": venue.session, "dropped": dropped}),
                );
                self.venue = venue;
                true
            }
            Reopened::Stopped => false,
        }
    }
}
