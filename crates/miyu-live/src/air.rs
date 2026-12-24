//! 直播间在不在播（施工 LV-64）：只算「现在该不该把直播会话交给对话引擎」，不碰钟、核心、网络，同 [`crate::auto`]。
//!
//! 直播包的状态分两层：**连着直播间**（`Stage` 里开着的那一份，自己连、断了重连，[`crate::auto`]）和**在播**（这里）。
//! 连着的时候弹幕的那一头把平台说的「连上时在不在播」「开播」「下播」交给 [`Air::heard`]；记行的那一头每转一圈问一次
//! [`Air::plan`]，照它交场景、关场景，做成了用 [`Air::set_handed`] 记下。
//!
//! 规矩：
//!
//! - 人用 `miyu live on` 开的（[`Air::forced`]）：不管在不在播都交着，直到 `off`、换直播间、包重新起来（这三样都换掉
//!   `Stage` 里开着的那一份，这里跟着从头来）。
//! - 自己连的：还没连上过的不交；平台说在播、读不到在不在播（当成在播）的交；平台说没在播的，没交着的不交，交着的
//!   （下播、重连以后读到没在播）过 [`SETTLE_MS`] 还是没在播才关：这当中又说在播的，不算下过播，场景不关。
//! - 交着的场景在引擎那一头没了（引擎重启过，施工 LV-67）：[`Air::lose`] 记下丢了，该交着的马上重交，重交不成的照
//!   [`Pace`]（和自己开同一个节奏）隔一会儿再试，连接一直留着。

use crate::auto::{Note, Pace};
use crate::stage::OnError;

/// 交着的时候，平台说没在播以后多久才关场景：10 秒。开播、下播的通知在一些平台上会抖（短时间里来回几次），这当中
/// 又开播的不算下过播。没有量过。
pub const SETTLE_MS: u64 = 10_000;

/// 平台说的在不在播。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    /// 在播（连上时读到在播，或者开播的通知）。
    Live,
    /// 没在播（连上时读到没在播，或者下播的通知）。
    Off,
    /// 连上了，读不到在不在播：当成在播。
    Unknown,
}

impl Heard {
    /// 连上时房间信息里的那一格：`Some(true)` 在播，`Some(false)` 没在播，`None` 读不到。
    #[must_use]
    pub fn from_room(live: Option<bool>) -> Heard {
        match live {
            Some(true) => Heard::Live,
            Some(false) => Heard::Off,
            None => Heard::Unknown,
        }
    }
}

/// 现在该做什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    /// 把直播会话交给引擎（同 `on` 的交场景、报插件）。
    Hand,
    /// 关场景（同 `off` 的关场景），连接留着。
    Close,
    /// 什么都不做。
    Nothing,
}

/// `status` 说的是哪一种。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// 人用 `miyu live on` 开的：不管在不在播都交着。
    Forced,
    /// 还没连上过，不知道在不在播：没交。
    Checking,
    /// 在播（下播以后还没过 [`SETTLE_MS`] 的也算）。
    Live,
    /// 读不到在不在播，当成在播。
    Unknown,
    /// 没在播：只连着，等开播。
    Waiting,
}

impl View {
    /// JSON 里的写法。
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            View::Forced => "forced",
            View::Checking => "checking",
            View::Live => "live",
            View::Unknown => "unknown",
            View::Waiting => "waiting",
        }
    }
}

/// 在不在播的状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Air {
    /// 人用 `miyu live on` 开的。
    forced: bool,
    /// 平台最近说的；还没连上过是 `None`。
    heard: Option<Heard>,
    /// 平台说没在播的时刻（毫秒，单调的）：交着的过 `settle_ms` 还是没在播才关。没交着的时候也记：可能正在交，交好以后从这一刻
    /// 算起（施工 LV-80 补）。
    off_since: Option<u64>,
    /// 直播会话现在交给引擎了没有。
    handed: bool,
    /// 一共交成过几次：问引擎「场景还在不在」以前记下，答回来时变了的，说明这当中别处重交过，那个答案不算（施工 LV-67）。
    times: u64,
    /// 场景丢了、还没重交成：什么时候再试。没丢的是 `None`。
    lost: Option<Pace>,
    /// 下播以后多久才关：[`SETTLE_MS`]，测试可以换。
    settle_ms: u64,
}

impl Air {
    /// 人用 `miyu live on` 开的（`forced`）照 [`Air::forced`]，自己连的照 [`Air::waiting`]。`handed` 是场景交了没有：人手动开
    /// 的也可能还没交（会话还在压，施工 LV-74），由记行的那一头交。
    #[must_use]
    pub fn new(forced: bool, handed: bool) -> Air {
        if handed {
            return Air::forced();
        }
        Air {
            forced,
            ..Air::waiting()
        }
    }

    /// 人用 `miyu live on` 开的：场景已经交了。
    #[must_use]
    pub fn forced() -> Air {
        Air {
            forced: true,
            heard: None,
            off_since: None,
            handed: true,
            times: 1,
            lost: None,
            settle_ms: SETTLE_MS,
        }
    }

    /// 自己连的：场景还没交，等平台说在不在播。
    #[must_use]
    pub fn waiting() -> Air {
        Air {
            forced: false,
            handed: false,
            ..Air::forced()
        }
    }

    /// 下播以后多久才关换成 `ms`（测试用）。
    #[cfg(test)]
    #[must_use]
    pub fn settle(mut self, ms: u64) -> Air {
        self.settle_ms = ms;
        self
    }

    /// 此刻 `now` 平台说了 `heard`。说没在播的，还没在等的从此刻起等 `settle_ms`（没交着的只记下）；说在播、读不到的不等了。
    pub fn heard(&mut self, now: u64, heard: Heard) {
        match heard {
            Heard::Off => {
                if self.off_since.is_none() {
                    self.off_since = Some(now);
                }
            }
            Heard::Live | Heard::Unknown => self.off_since = None,
        }
        self.heard = Some(heard);
    }

    /// `miyu live on`：不管在不在播都交着。
    pub fn force(&mut self) {
        self.forced = true;
        self.off_since = None;
    }

    /// 是不是人用 `miyu live on` 开的（测试看）。
    #[cfg(test)]
    #[must_use]
    pub fn is_forced(&self) -> bool {
        self.forced
    }

    /// 场景交了（`true`，重交的也算）、关了（`false`）。
    pub fn set_handed(&mut self, handed: bool) {
        self.handed = handed;
        self.lost = None;
        if handed {
            self.times += 1;
        } else {
            self.off_since = None;
        }
    }

    /// 交着的是第几次交的；没交着的是 `None`（不用去问引擎）。
    #[must_use]
    pub fn handed_time(&self) -> Option<u64> {
        self.handed.then_some(self.times)
    }

    /// 引擎说它手里没有场景了，问的时候交着的是第 `time` 次交的：记下丢了，交回 `true`。这当中关了、重交过的不算丢。
    pub fn lose(&mut self, time: u64) -> bool {
        if self.handed_time() != Some(time) {
            return false;
        }
        self.set_handed(false);
        self.lost = Some(Pace::default());
        true
    }

    /// 场景丢了、还没重交成。
    #[must_use]
    pub fn is_lost(&self) -> bool {
        self.lost.is_some()
    }

    /// 此刻 `now` 重交不成，原因 `why`：排下一次，要记进后台日志的交回那一条（[`Pace::failed`]）。
    pub fn not_handed(&mut self, now: u64, why: OnError) -> Option<Note> {
        self.lost.get_or_insert_with(Pace::default).failed(now, why)
    }

    /// 对话引擎重新就绪了：丢了、因为它没就绪在等的马上就试。
    pub fn engine_back(&mut self) {
        if let Some(pace) = &mut self.lost {
            pace.engine_back();
        }
    }

    /// 直播会话现在交给引擎了没有。
    #[must_use]
    pub fn is_handed(&self) -> bool {
        self.handed
    }

    /// 此刻 `now` 来的行记不记进会话：场景交着的记；丢了、正在重交的也记（AI 回来以后看得到，施工 LV-67）。
    #[must_use]
    pub fn takes(&self, now: u64) -> bool {
        self.handed || (self.is_lost() && self.wanted(now))
    }

    /// 此刻 `now` 该不该交着。弹幕、礼物也照它：不该交着的不进筛子、不记进会话。
    #[must_use]
    pub fn wanted(&self, now: u64) -> bool {
        if self.forced {
            return true;
        }
        match self.heard {
            None => false,
            Some(Heard::Live | Heard::Unknown) => true,
            Some(Heard::Off) => {
                self.handed
                    && self
                        .off_since
                        .is_some_and(|at| now < at.saturating_add(self.settle_ms))
            }
        }
    }

    /// 此刻 `now` 该做什么。
    #[must_use]
    pub fn plan(&self, now: u64) -> Plan {
        match (self.wanted(now), self.handed) {
            (true, false) if self.lost.as_ref().is_none_or(|pace| pace.due(now)) => Plan::Hand,
            (false, true) => Plan::Close,
            _ => Plan::Nothing,
        }
    }

    /// `status` 说哪一种。
    #[must_use]
    pub fn view(&self) -> View {
        if self.forced {
            return View::Forced;
        }
        match self.heard {
            None => View::Checking,
            Some(Heard::Unknown) => View::Unknown,
            Some(Heard::Live) => View::Live,
            Some(Heard::Off) if self.handed => View::Live,
            Some(Heard::Off) => View::Waiting,
        }
    }
}

#[cfg(test)]
mod tests;
