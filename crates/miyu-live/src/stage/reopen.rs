//! 直播会话被删了自己重开（施工 LV-48 丁）：核心对删掉的会话（`session.delete` 把它挪进回收处，挪进去以后就是删了，
//! 没有另一种「删」）一律回 `session_not_found`（核心 `docs/zh/reference/sessions.md` 的错误表和 `session.delete` 一节，
//! `crates/miyu-endpoint/src/refusal.rs` 的 `NOT_FOUND`）。记行的那一头碰到它就叫 [`Reopen::run`]。
//!
//! 照 `on` 的同一条路：`venue.session`（不带 `fresh`：删掉的找不到，核心另造一个）、记直播的说明、起标题、交场景、报
//! 插件；弹幕的连接不断。拿的是和自动开、`off`、换房间同一把先后的锁：拿到锁以后排队已经关了（`off`、换房间在前面
//! 做完了）的什么都不做；重开的时候来的 `off` 等它开完再关。重开不成的：关掉（同 `off`），交给钩子（服务照自己开的
//! 那一套排重试），不原地打转。
//!
//! 场景没交（直播间没在播，施工 LV-64）的时候会话被删了：只造会话、记说明、起标题，不交场景（开播以后照在不在播交）。

use std::path::Path;
use std::sync::{Arc, Mutex};

use miyu_ext::Core;
use serde_json::json;

use super::{Aired, Failed, OnError, Running, close, entitle, lock, stop};
use crate::cap::Cap;
use crate::desk::Inbox;
use crate::eventlog::EventLog;
use crate::model::SessionModel;
use crate::scene::{self, Venue};
use crate::settings::Settings;
use crate::standing::Standing;

/// 重开要用的：和 `Stage` 共用的开着的样子、先后的锁、重开不成时的钩子，和后台日志。
pub struct Reopen {
    pub(super) running: Arc<Mutex<Option<Running>>>,
    pub(super) turn: Arc<Mutex<()>>,
    pub(super) failed: Arc<Mutex<Option<Failed>>>,
    pub(super) log: Arc<EventLog>,
    pub(super) standing: Arc<Standing>,
    /// 照在不在播交了、关了场景以后叫的钩子（施工 LV-64，`air.rs`）。
    pub(super) aired: Arc<Mutex<Option<Aired>>>,
    /// 直播会话照设置用哪个对话模型（施工 LV-65）。
    pub(super) model: Arc<SessionModel>,
    /// 直播会话的上下文上限（施工 LV-74）。
    pub(super) cap: Arc<Cap>,
}

/// [`Reopen::run`] 的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reopened {
    /// 重开了：新的会话（直播间照旧）。
    New(Venue),
    /// 没开：直播已经关了（排队关了、换了房间），或者重开不成、关掉了。记行的那一头不再交东西。
    Stopped,
}

impl Reopen {
    /// 会话 `old` 没有了：重开。`inbox` 是调用的那个记行的那一头的排队：拿到锁时它已经关了的，说明 `off`、换房间做在了
    /// 前面，什么都不做。别的线程已经换上了新会话的，交回它。
    pub fn run(&self, core: &Core, inbox: &Inbox, old: &str) -> Reopened {
        let _turn = lock(&self.turn);
        if inbox.is_closed() {
            return Reopened::Stopped;
        }
        let (room, hand) = match lock(&self.running).as_ref() {
            Some(now) if now.venue.session == old => (now.venue.room, lock(&now.air).is_handed()),
            Some(now) => return Reopened::New(now.venue.clone()),
            None => return Reopened::Stopped,
        };
        let settings = Settings::from_config(&core.config());
        match self.open(core, room, &settings, hand) {
            Ok(venue) => {
                if let Some(now) = lock(&self.running).as_mut() {
                    now.venue = venue.clone();
                    now.sandbox = settings.sandbox;
                    now.sandbox_failed = None;
                    if hand {
                        lock(&now.air).set_handed(true);
                    }
                }
                Reopened::New(venue)
            }
            Err(why) => {
                self.log.note_now(
                    "reopen_failed",
                    json!({"old": old, "why": format!("{why:?}")}),
                );
                let previous = lock(&self.running).take();
                if let Some(previous) = previous {
                    stop(core, &self.log, previous);
                }
                let hook = lock(&self.failed).clone();
                if let Some(hook) = hook {
                    hook(&why);
                }
                Reopened::Stopped
            }
        }
    }

    /// 照 `on` 的第 1 到 3 步开一个新的会话：造会话、记说明、设对话模型和上下文上限、起标题（被拒的记日志照开）、交场景、报
    /// 插件（`hand` 是假的不交，施工 LV-64）。
    fn open(
        &self,
        core: &Core,
        room: u64,
        settings: &Settings,
        hand: bool,
    ) -> Result<Venue, OnError> {
        let state = self.log.path().and_then(Path::parent);
        let (venue, created) =
            scene::open(core, room, settings, state, &self.standing).map_err(OnError::Refused)?;
        // 删掉的会话找不回来，重开的都是新造的，不用再看选的模型还在不在。
        let _ = self.model.opened(core, &venue.session, created);
        // 新造的只设上下文上限，不用压（施工 LV-74）。
        self.cap.opened(core, &venue.session, created);
        entitle(core, &self.log, &venue, created, state);
        if !hand {
            return Ok(venue);
        }
        match scene::hand_over(core, &venue, &settings.banned) {
            Ok(_) => Ok(venue),
            Err((why, handed)) => {
                if handed {
                    close(core, &self.log, &venue);
                }
                Err(OnError::Refused(why))
            }
        }
    }
}
