//! 照在不在播交场景、关场景（施工 LV-64，[`crate::air`]）。
//!
//! - 记行的那一头每转一圈问一次共用的 [`Air`]，该做的叫 [`Reopen::air`]：拿和 `on`、`off`、换房间、重开同一把先后的锁
//!   （拿到锁以后排队已经关了的什么都不做），再问一次（别的线程可能已经做了），照 `on` 的第 2、3 步交场景（带同一份禁词）
//!   或者照 `off` 的那一步关场景，连接留着。交不成的：关掉（同 `off`），交给重开不成的那个钩子，服务照自己开的那一套排
//!   重试（同 `reopen.rs`）。丢了场景在重交的（`lost.rs`，施工 LV-67）不关：连接、「人手动开的」都留着，隔一会儿再试；会话
//!   没有了的交回 [`Handed::Gone`]，记行的那一头照被删了重开。
//! - 已经自己连着同一个直播间的 `on`（[`Stage::force`]）：场景还没交的马上交，交成了改成人手动开的；交不成的什么都不改、
//!   交回原因，连接照旧。
//!
//! 交场景以前，还在压上下文的直播会话先叫停（施工 LV-74，[`crate::cap`]），一刻也不等；没在播、场景没交着的时候才压，也在
//! [`Reopen::air`] 里拿着那把锁做，所以不会和交场景碰在一起。
//!
//! 交了、关了都在后台日志里记一条 `air`（`on`、现在是哪一种、会话），再叫 [`Stage::when_aired`] 的钩子。

use std::sync::{Arc, Mutex};

use miyu_ext::Core;
use serde_json::json;

use super::{Aired, OnError, Reopen, Running, Stage, close, lock, stop};
use crate::air::{Air, Plan, View};
use crate::desk::Inbox;
use crate::eventlog::EventLog;
use crate::scene::{self, Refused, Venue};

/// [`Reopen::air`] 做了什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handed {
    /// 交了场景。
    On,
    /// 关了场景，连接留着：记行的那一头丢掉排着等判的、等着交的。
    Off,
    /// 什么都没做：不该做，或者别的线程先做了。
    Nothing,
    /// 交不成、关掉了（同 `off`），或者直播已经关了：记行的那一头不再交东西。
    Stopped,
    /// 直播会话没有了（被删了）：记行的那一头去重开（施工 LV-67）。
    Gone,
}

/// 后台日志记一条 `air`，叫钩子。
fn note(log: &EventLog, aired: &Mutex<Option<Aired>>, air: &Mutex<Air>, venue: &Venue, on: bool) {
    let view = lock(air).view();
    log.note_now(
        "air",
        json!({"on": on, "air": view.code(), "session": venue.session}),
    );
    let hook = lock(aired).clone();
    if let Some(hook) = hook {
        hook(on);
    }
}

impl Stage {
    /// `on` 的第 2、3 步：人手动开的（`forced`）交场景、报插件，交回 AI 的叫法；自己连的只向引擎要叫法
    /// （[`scene::names`]），不交场景。交不成的把交过去了一半的关掉。
    ///
    /// # Errors
    ///
    /// 引擎没有、被占着、拒了、太旧；核心拒了插件。
    pub(super) fn hand_or_name(
        &self,
        core: &Core,
        venue: &Venue,
        banned: &[String],
        forced: bool,
    ) -> Result<Vec<String>, OnError> {
        if !forced {
            return scene::names(core).map_err(OnError::Refused);
        }
        self.cap.give_way(core, &venue.session);
        scene::hand_over(core, venue, banned).map_err(|(why, handed)| {
            if handed {
                close(core, &self.log, venue);
            }
            OnError::Refused(why)
        })
    }

    /// 已经开着同一个直播间时的 `on`：场景还没交的马上交（带 `banned`），交成了（或者本来就交着）改成人手动开的。
    ///
    /// # Errors
    ///
    /// 交不成：什么都不改（交过去了一半的关掉），连接照旧。
    pub(super) fn force(
        &self,
        core: &Core,
        now: &Running,
        banned: &[String],
    ) -> Result<(), OnError> {
        if lock(&now.air).is_handed() {
            lock(&now.air).force();
            return Ok(());
        }
        self.cap.give_way(core, &now.venue.session);
        match scene::hand_over(core, &now.venue, banned) {
            Ok(_) => {
                {
                    let mut air = lock(&now.air);
                    air.force();
                    air.set_handed(true);
                }
                note(&self.log, &self.aired, &now.air, &now.venue, true);
                Ok(())
            }
            Err((why, handed)) => {
                if handed {
                    close(core, &self.log, &now.venue);
                }
                Err(OnError::Refused(why))
            }
        }
    }
}

impl Reopen {
    /// 会话 `session` 等着压上下文，并且到了该做的时候（施工 LV-74）。
    pub fn due(&self, session: &str) -> bool {
        self.cap.due(session)
    }

    /// 记行的那一头（排队是 `inbox`，会话是 `venue`，禁词 `banned`）在此刻 `now`（单调的毫秒）照在不在播交、关场景；没在播、
    /// 场景没交着的，给等着压的会话压一次（施工 LV-74）。
    pub fn air(
        &self,
        core: &Core,
        inbox: &Inbox,
        venue: &Venue,
        banned: &[String],
        now: u64,
    ) -> Handed {
        let _turn = lock(&self.turn);
        if inbox.is_closed() {
            return Handed::Stopped;
        }
        let air: Arc<Mutex<Air>> = match lock(&self.running).as_ref() {
            Some(running) if running.venue.session == venue.session => Arc::clone(&running.air),
            Some(_) => return Handed::Nothing,
            None => return Handed::Stopped,
        };
        let (plan, view) = {
            let air = lock(&air);
            (air.plan(now), air.view())
        };
        if plan == Plan::Hand {
            self.cap.give_way(core, &venue.session);
        }
        match plan {
            Plan::Nothing => {
                // 下播还没过 10 秒的、丢了场景在重交的、还不知道在不在播的，都不是 `Waiting`。
                if view == View::Waiting && self.cap.due(&venue.session) {
                    self.cap.press(core, &venue.session);
                }
                Handed::Nothing
            }
            Plan::Close => {
                close(core, &self.log, venue);
                lock(&air).set_handed(false);
                note(&self.log, &self.aired, &air, venue, false);
                Handed::Off
            }
            Plan::Hand => match scene::hand_over(core, venue, banned) {
                Ok(_) => {
                    lock(&air).set_handed(true);
                    note(&self.log, &self.aired, &air, venue, true);
                    Handed::On
                }
                Err((why, handed)) => {
                    if handed {
                        close(core, &self.log, venue);
                    }
                    if scene::session_gone(&why) {
                        return Handed::Gone;
                    }
                    if lock(&air).is_lost() {
                        self.put_off(&air, now, why);
                        return Handed::Nothing;
                    }
                    // 原因记在服务的 `auto` 那一条里（同一个原因不是每次都记）。
                    let why = OnError::Refused(why);
                    let previous = lock(&self.running).take();
                    if let Some(previous) = previous {
                        stop(core, &self.log, previous);
                    }
                    let hook = lock(&self.failed).clone();
                    if let Some(hook) = hook {
                        hook(&why);
                    }
                    Handed::Stopped
                }
            },
        }
    }
    /// 丢了的场景这一次没重交成：排下一次；要记日志的记一条 `scene`（同一个原因不是每次都记）。
    pub fn put_off(&self, air: &Mutex<Air>, now: u64, why: Refused) {
        let note = lock(air).not_handed(now, OnError::Refused(why));
        if let Some(note) = note {
            self.log.note_now(
                "scene",
                json!({"why": note.code, "retry_in_ms": note.retry_in_ms}),
            );
        }
    }
}
