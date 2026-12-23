//! 该不该开着（施工 LV-40 甲）：只算「现在该做什么」，不碰钟、网络、磁盘。进来的是此刻（毫秒）、设置里的直播间号、
//! 现在开着哪个直播间、上一次开的结果、`off` 的停住和 `on` 的解除；出去的是「开这个直播间」「关掉」「什么都不做」和
//! 下一次什么时候再试。服务那一头（`service/keep.rs`）每秒问一次、`on`、`off`、配置推送时也问，照做。
//!
//! 设置里的直播间号由这里自己记着上一次看到的是什么：变了（推送改了、清空了、填上了）才算「改了」，这时解除停住、
//! 马上照新的开或者关。没变的时候，开着别的直播间（`miyu live on <房间号>` 开的）也不去换。

use crate::scene::Refused;
use crate::stage::OnError;

/// 对话引擎没有就绪、正忙时，第一次过多久再试：3 秒，之后每次翻倍。
pub const FIRST_MS: u64 = 3_000;
/// 翻倍到这里为止；别的原因每次都过这么久再试：30 秒。
pub const MAX_MS: u64 = 30_000;
/// 同一个原因连着出现时，后台日志隔多久再记一条：5 分钟。
pub const LOG_EVERY_MS: u64 = 300_000;

/// 现在该做什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    /// 开这个直播间（开着别的会先关掉，同 `miyu live on`）。
    Open(u64),
    /// 关掉。
    Close,
    /// 什么都不做。
    Nothing,
}

/// 没开成以后排着的下一次。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retry {
    /// 到这个时刻（毫秒）再试。
    pub at_ms: u64,
    /// 这一次等了多久：下一次翻倍的依据。
    pub wait_ms: u64,
    /// 为什么没开成。
    pub why: OnError,
}

/// 没开成、要记进后台日志的一条：原因码和多久以后再试。同一个原因连着出现时不是每次都有。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Note {
    /// 原因码（同 `on` 回的错误码）。
    pub code: &'static str,
    /// 多久以后再试，毫秒。
    pub retry_in_ms: u64,
}

/// 关着的时候是哪一种（`status` 用；开着的由调用的一方自己看）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum View {
    /// 设置里没有直播间号。
    NoRoom,
    /// 被 `miyu live off` 停住了。
    Paused,
    /// 在等下一次：还有多久、上一次为什么没开成（还没试过的是 `None`，马上就试）。
    Retrying {
        /// 还有多久，毫秒。
        in_ms: u64,
        /// 上一次为什么没开成。
        why: Option<OnError>,
    },
}

/// 没成以后隔多久再试、要不要记日志：自己开（[`Auto`]）和场景丢了重交（[`crate::air::Air`]，施工 LV-67）照同一个节奏。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pace {
    /// 排着的下一次。
    retry: Option<Retry>,
    /// 后台日志上一次记的原因码和时刻。
    logged: Option<(&'static str, u64)>,
}

/// 自己开的状态。
#[derive(Debug, Default)]
pub struct Auto {
    /// 看过设置没有：头一次看到的直播间号不算「改了」。
    looked: bool,
    /// 上一次看到的设置里的直播间号。
    seen: Option<u64>,
    /// 被 `miyu live off` 停住了。
    paused: bool,
    /// 没开成以后的节奏。
    pace: Pace,
}

/// 没开成的原因码，和是不是「过一会儿多半就好」的那一种（对话引擎还没就绪、正忙：间隔从 3 秒起翻倍）。直播间号
/// 没有填不算没开成（不重试），是 `None`。
#[must_use]
pub fn classify(why: &OnError) -> Option<(&'static str, bool)> {
    Some(match why {
        OnError::NoRoom => return None,
        OnError::Refused(Refused::NoEngine) => ("no_engine", true),
        OnError::Refused(Refused::Busy) => ("busy", true),
        OnError::Refused(Refused::TooOldForBanned | Refused::TooOldForRest) => {
            ("engine_too_old", false)
        }
        OnError::Refused(Refused::Core { .. }) => ("refused", false),
        OnError::Banned(crate::scene::TooMuch::Words(_)) => ("too_many_banned", false),
        OnError::Banned(crate::scene::TooMuch::Long(_)) => ("banned_too_long", false),
        OnError::Connect(_) => ("connect_failed", false),
        // 判官装不上是打包的错，等也不会好，照「别的原因」每 30 秒一次（施工 LV-41 甲）。
        OnError::Judge(_) => ("judge_broken", false),
    })
}

impl Pace {
    /// 到了再试的时刻没有（没有排着的就是到了）。
    #[must_use]
    pub fn due(&self, now_ms: u64) -> bool {
        self.retry
            .as_ref()
            .is_none_or(|retry| now_ms >= retry.at_ms)
    }

    /// 此刻 `now_ms` 没成，原因 `why`：排下一次（对话引擎没就绪、正忙的接着上一次翻倍，最多 30 秒；别的 30 秒）。
    /// 要记进后台日志的交回那一条：同一个原因连着出现时只有头一次和每满 5 分钟有。直播间号没有填的什么都不排。
    pub fn failed(&mut self, now_ms: u64, why: OnError) -> Option<Note> {
        let (code, soon) = classify(&why)?;
        let wait_ms = match &self.retry {
            _ if !soon => MAX_MS,
            Some(last) if classify(&last.why).is_some_and(|(_, soon)| soon) => {
                last.wait_ms.saturating_mul(2).min(MAX_MS)
            }
            _ => FIRST_MS,
        };
        self.retry = Some(Retry {
            at_ms: now_ms.saturating_add(wait_ms),
            wait_ms,
            why,
        });
        let quiet = self
            .logged
            .is_some_and(|(last, at)| last == code && now_ms.saturating_sub(at) < LOG_EVERY_MS);
        if quiet {
            return None;
        }
        self.logged = Some((code, now_ms));
        Some(Note {
            code,
            retry_in_ms: wait_ms,
        })
    }

    /// 对话引擎重新就绪了：因为它没就绪排着的下一次改成马上（再不成的接着翻倍）；别的原因照旧等。
    pub fn engine_back(&mut self) {
        if let Some(retry) = &mut self.retry
            && retry.why == OnError::Refused(Refused::NoEngine)
        {
            retry.at_ms = 0;
        }
    }
}

impl Auto {
    /// 此刻 `now_ms`、设置里的直播间号 `room`、现在开着的直播间 `running`：该做什么。
    ///
    /// 设置里的直播间号和上一次看到的不一样，算「改了」：解除停住、忘掉排着的重试，填上的、换了的马上开，清空的
    /// 马上关。没改的时候：停住了、没有直播间号、已经开着（不管开的是哪个）都什么都不做；关着的到了重试的时刻才开。
    pub fn plan(&mut self, now_ms: u64, room: Option<u64>, running: Option<u64>) -> Plan {
        let changed = self.looked && self.seen != room;
        self.looked = true;
        self.seen = room;
        if changed {
            self.paused = false;
            self.pace = Pace::default();
        }
        let Some(room) = room else {
            return if changed && running.is_some() {
                Plan::Close
            } else {
                Plan::Nothing
            };
        };
        if self.paused || running == Some(room) {
            return Plan::Nothing;
        }
        if running.is_some() {
            return if changed {
                Plan::Open(room)
            } else {
                Plan::Nothing
            };
        }
        if self.pace.due(now_ms) {
            Plan::Open(room)
        } else {
            Plan::Nothing
        }
    }

    /// 开成了：忘掉排着的重试，下一次再不成从 3 秒重新起。
    pub fn opened(&mut self) {
        self.pace = Pace::default();
    }

    /// 此刻 `now_ms` 没开成，原因 `why`：照 [`Pace::failed`] 排下一次。
    pub fn failed(&mut self, now_ms: u64, why: OnError) -> Option<Note> {
        self.pace.failed(now_ms, why)
    }

    /// 对话引擎重新就绪了（施工 LV-67）：因为它没就绪排着的下一次不等了，马上就试。
    pub fn engine_back(&mut self) {
        self.pace.engine_back();
    }

    /// `miyu live off`：停住，不再自己开，直到 [`Auto::resume`] 或者设置里的直播间号改了。
    pub fn pause(&mut self) {
        self.paused = true;
    }

    /// `miyu live on`：解除停住，忘掉排着的重试（马上就开）。
    pub fn resume(&mut self) {
        self.paused = false;
        self.pace.retry = None;
    }

    /// 停住了没有（测试看）。
    #[cfg(test)]
    #[must_use]
    pub fn paused(&self) -> bool {
        self.paused
    }

    /// 关着的时候是哪一种：此刻 `now_ms`、设置里的直播间号 `room`。
    #[must_use]
    pub fn view(&self, now_ms: u64, room: Option<u64>) -> View {
        if room.is_none() {
            return View::NoRoom;
        }
        if self.paused {
            return View::Paused;
        }
        match &self.pace.retry {
            Some(retry) => View::Retrying {
                in_ms: retry.at_ms.saturating_sub(now_ms),
                why: Some(retry.why.clone()),
            },
            None => View::Retrying {
                in_ms: 0,
                why: None,
            },
        }
    }
}

#[cfg(test)]
mod tests;
