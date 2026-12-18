//! 筛子（施工 LV-8）：从直播间的事件里挑出要给 AI 看的。丢掉不用看的，合并重复的，付费的一定留下，普通弹幕按预算挑好的。
//!
//! 纯的确定性状态机：不开线程、不读时钟、不做输入输出。调用者交「现在的毫秒数」和一个输入给 [`Sieve::handle`]，拿回要
//! 交出去的东西；[`Sieve::deadline`] 说下一次需要被叫醒的时刻（合并窗口到期、令牌回来、候选池里的弹幕等满、摘要到点），
//! 调用者到点交一个 [`Input::Tick`]。同一串输入，交出的东西完全相同。
//!
//! 筛子不认平台：输入是 `live-event` 的事件。
//!
//! ```
//! use live_sieve::{Config, Input, Output, Sieve};
//! use live_event::{Chat, Event, User};
//!
//! let mut sieve = Sieve::new(Config::default());
//! let chat = Chat {
//!     user: User::new(7, "观众甲".into()),
//!     text: "今天唱什么歌？".into(),
//!     emoticon: false,
//!     badge: None,
//!     member: None,
//!     is_streamer: false,
//!     is_moderator: false,
//!     time_ms: 0,
//! };
//! let out = sieve.handle(1_000, Input::Event(Event::Chat(chat)));
//! assert!(matches!(&out[..], [Output::Line(line)] if line.text == "今天唱什么歌？"));
//! while let Some(at) = sieve.deadline() {
//!     sieve.handle(at, Input::Tick);
//! }
//! ```

mod bucket;
mod config;
mod echo;
mod gifts;
mod pool;
mod sieve;
mod text;
mod types;

#[cfg(test)]
mod property;
#[cfg(test)]
mod rng;
#[cfg(test)]
mod tests;

pub use config::{Budget, Config, Scores};
pub use pool::{Facts, score};
pub use sieve::Sieve;
pub use types::{
    Category, Digest, Dropped, Held, Input, Line, Live, Output, Paid, Reason, Stats, Via, Who,
};

/// 刷屏表最多记几句：256，多了丢最旧的。
pub const ECHO_MAX: usize = 256;
/// 刷屏表里每一句最多记几个用户编号（数人用）：32，记满以后没见过的都当作新的人。
pub const ECHO_IDS_MAX: usize = 32;
/// 合并中的礼物最多几份：256，满了提前结束最早的一份（钱不丢）。
pub const GIFTS_MAX: usize = 256;
/// 小礼物摘要最多记几个人（数人用）：256，记满以后没见过的都当作新的人。
pub const DONORS_MAX: usize = 256;
/// 候选池最多几条，配置再大也不超过它：64。
pub const POOL_MAX: usize = 64;
/// 刷屏表里的句子最多留几个字：200。
pub const TEXT_MAX: usize = 200;
/// 打开记录时最多留几条被丢的弹幕：1024，多了丢最旧的。
pub const TRACE_MAX: usize = 1_024;
