//! 筛子交出来的东西写成要记进会话的一条（施工 LV-10 第三节乙的身份表、`kind` 和 `words`）。
//!
//! | 是谁 | `as.external` |
//! |---|---|
//! | 主播自己（筛子标了是主播） | `live:owner` |
//! | 用户编号不是 0 的观众 | `live:u<编号>` |
//! | 用户编号是 0 的观众 | `live:anon` |
//! | 摘要 | `live:audience`，名字 `audience` |
//!
//! 开播、下播没有给模型看的字（施工单丙节没有写），不进会话，只进后台日志。
//!
//! 哪几条先判接不接、照先后交给引擎（施工 LV-35 丁，[`crate::desk`]）：不付费的观众弹幕（普通的、点名的，不是主播、
//! 房管发的）和刷屏的摘要。付费的、主播和房管的弹幕、小礼物的摘要（施工 LV-48 甲）记进会话以后马上告诉引擎。
//!
//! 小礼物的摘要照付费的交：`kind` 是 `paid`，`words` 是空的（摘要里的人可能很多，不要求说到哪个名字；引擎对空的 `words`
//! 不查致谢，语音仓库 `service/conversation.rs` 的 `kind`、`voice-floor` 的 `thanks.rs`）。

use live_sieve::{Category, Digest, Output, Who};

use crate::words;

/// 主人在这个平台上的身份，同清单 `[connection] owner`。
pub const OWNER: &str = "live:owner";
/// 摘要的身份。
pub const AUDIENCE: &str = "live:audience";
/// 摘要的名字。
pub const AUDIENCE_NAME: &str = "audience";
/// `venue.name` 最多几个字（核心的上限）。
pub const NAME_MAX: usize = 64;

/// `conversation.write` 的 `kind`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 普通的、摘要。
    Plain,
    /// 叫了 AI。
    Named,
    /// 付费的。
    Paid,
}

impl Kind {
    /// 约定里的写法。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Plain => "plain",
            Kind::Named => "named",
            Kind::Paid => "paid",
        }
    }
}

/// 要记进会话的一条。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// `as.external`。
    pub external: String,
    /// `venue.name`；空的不写（昵称命中禁词被拿掉了）。
    pub name: String,
    /// 记进会话的文字。
    pub text: String,
    /// `conversation.write` 的 `kind`。
    pub kind: Kind,
    /// 只有 `paid` 用：发的人的昵称；名字不完整时是空的。
    pub words: Vec<String>,
    /// 记进会话以后先照「接弹幕」的规矩判接不接，接的照先后告诉引擎（不付费的观众弹幕、摘要）；`false` 的马上告诉引擎。
    pub judged: bool,
}

impl Entry {
    /// `conversation.write` 的 `from`：名字，没有名字的用身份。
    #[must_use]
    pub fn from(&self) -> &str {
        if self.name.is_empty() {
            &self.external
        } else {
            &self.name
        }
    }
}

fn identity(who: &Who) -> String {
    if who.streamer {
        OWNER.to_string()
    } else if who.id == 0 {
        "live:anon".to_string()
    } else {
        format!("live:u{}", who.id)
    }
}

/// 筛子交出来的一样东西写成一条；不进会话的（开播、下播）是 `None`。
#[must_use]
pub fn entry(output: &Output) -> Option<Entry> {
    match output {
        Output::Line(line) => {
            let name: String = line.who.name.chars().take(NAME_MAX).collect();
            let free = line.who.streamer || line.who.moderator;
            let (kind, words) = match &line.category {
                Category::Paid { .. } => {
                    let complete = !line.who.name_incomplete && !name.is_empty();
                    (
                        Kind::Paid,
                        if complete {
                            vec![name.clone()]
                        } else {
                            Vec::new()
                        },
                    )
                }
                Category::Named => (Kind::Named, Vec::new()),
                Category::Plain => (Kind::Plain, Vec::new()),
            };
            Some(Entry {
                external: identity(&line.who),
                name,
                text: words::line(line),
                kind,
                words,
                judged: kind != Kind::Paid && !free,
            })
        }
        Output::Digest(digest) => {
            // 小礼物的摘要照付费的马上交；刷屏的摘要照普通弹幕判。
            let gifts = matches!(digest, Digest::SmallGifts { .. });
            Some(Entry {
                external: AUDIENCE.to_string(),
                name: AUDIENCE_NAME.to_string(),
                text: words::digest(digest),
                kind: if gifts { Kind::Paid } else { Kind::Plain },
                words: Vec::new(),
                judged: !gifts,
            })
        }
        Output::Live(_) => None,
    }
}

#[cfg(test)]
mod tests;
