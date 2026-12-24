//! 流量（施工 LV-13 第二节丁）：这一次 `on` 以来连接交来的事件各有多少条，筛子放过的、摘要、丢掉的各有多少。
//!
//! 进来的照 `live-bili` 交来的事件数（[`Incoming`]）；出去的、丢掉的读筛子自己的记数（`live_sieve::Stats`），不在这里
//! 重算筛子的逻辑；「没念的句子」是对话引擎推来的 `withheld` 的条数（施工 LV-15）；判断了几次、其中要接几次、引擎排满
//! 没交出去几条是记行的那一头记的（施工 LV-35 戊，[`Replies`]）；交给引擎以后等太久、没轮到回答的（`engine_late`）是引擎
//! 推来的 `why` 为 `late` 的 `dropped` 的条数（施工 LV-71），和等判断太久的（`late`）分开；`off_air` 是没在播的时候来了、
//! 没交给 AI 的弹幕和礼物（施工 LV-64，`Watch::off_air`；`status` 里在在不在播那一句里说）。`miyu live status` 印一段，
//! `events.jsonl` 里每分钟记一条同样内容的。

use live_event::Event;
use serde_json::{Value, json};

use crate::human::{Say, say};
use crate::pump::Watch;
use crate::reply::Judge;

/// 多久记一条流量：60 秒。
pub const EVERY_MS: u64 = 60_000;

/// 连接交来的事件各有多少条。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Incoming {
    /// 弹幕（含表情弹幕）。
    pub chats: u64,
    /// 礼物（每一条，含免费的）。
    pub gifts: u64,
    /// 醒目留言。
    pub super_chats: u64,
    /// 上舰。
    pub memberships: u64,
    /// 进场。
    pub enters: u64,
    /// 关注。
    pub follows: u64,
    /// 分享。
    pub shares: u64,
    /// 别的（人数这一类、开播下播、连接状态）。
    pub other: u64,
}

impl Incoming {
    /// 数一个事件。
    pub fn count(&mut self, event: &Event) {
        let slot = match event {
            Event::Chat(_) => &mut self.chats,
            Event::Gift(_) => &mut self.gifts,
            Event::SuperChat(_) => &mut self.super_chats,
            Event::Membership(_) => &mut self.memberships,
            Event::Enter(_) => &mut self.enters,
            Event::Follow(_) => &mut self.follows,
            Event::Share(_) => &mut self.shares,
            Event::LiveStart | Event::LiveEnd | Event::Count { .. } | Event::Connection(_) => {
                &mut self.other
            }
        };
        *slot += 1;
    }
}

/// 记行的那一头记的判断和交给引擎的数（施工 LV-35 戊）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Replies {
    /// 问判官问出了结论的次数（判不了的也算一次）。
    pub judged: u64,
    /// 其中结论是要接的次数。
    pub accepted: u64,
    /// 排着等判太久（排满了被后来的挤掉）、没问也没交的条数（施工 LV-41 丙）。
    pub late: u64,
    /// 交给引擎时引擎回 `busy`（还没播的回答排满了）、没交出去的条数。
    pub busy: u64,
}

/// 记进日志、交给 `status` 的样子。
#[must_use]
pub fn json(watch: &Watch) -> Value {
    let (incoming, sieve) = (&watch.incoming, &watch.sieve);
    json!({
        "in": {"chats": incoming.chats, "gifts": incoming.gifts, "super_chats": incoming.super_chats,
               "memberships": incoming.memberships, "enters": incoming.enters, "follows": incoming.follows,
               "shares": incoming.shares, "other": incoming.other},
        "lines": {"paid": sieve.out_paid, "named": sieve.out_named, "plain": sieve.out_plain},
        "digests": {"echo": sieve.out_echo, "small_gifts": sieve.out_small_gifts},
        "dropped": {"banned": sieve.banned, "emoticon": sieve.emoticon, "empty": sieve.empty,
                    "echo": sieve.echo, "pool_full": sieve.pool_full, "pool_expired": sieve.pool_expired},
        "withheld": watch.withheld,
        "engine_late": watch.engine_late,
        "judged": watch.replies.judged,
        "accepted": watch.replies.accepted,
        "late": watch.replies.late,
        "busy": watch.replies.busy,
        "off_air": watch.off_air,
    })
}

/// `status` 印的四行（给人看的，照语言）。最后一行说判断和引擎排满的数；`judge` 是都接的不说判断那半句。
#[must_use]
pub fn lines(language: &str, watch: &Watch, judge: Judge) -> Vec<String> {
    let (incoming, sieve) = (&watch.incoming, &watch.sieve);
    let tell = |what: Say, numbers: &[u64]| {
        let numbers: Vec<String> = numbers.iter().map(ToString::to_string).collect();
        let args: Vec<&str> = numbers.iter().map(String::as_str).collect();
        say(language, what, &args)
    };
    vec![
        tell(
            Say::TrafficIn,
            &[
                incoming.chats,
                incoming.gifts,
                incoming.super_chats,
                incoming.memberships,
                incoming.enters,
                incoming.follows,
                incoming.shares,
                incoming.other,
            ],
        ),
        tell(
            Say::TrafficOut,
            &[
                sieve.out_paid,
                sieve.out_named,
                sieve.out_plain,
                sieve.out_echo,
                sieve.out_small_gifts,
                watch.withheld,
                watch.engine_late,
            ],
        ),
        tell(
            Say::TrafficDropped,
            &[
                sieve.banned,
                sieve.emoticon,
                sieve.empty,
                sieve.echo,
                sieve.pool_full,
                sieve.pool_expired,
            ],
        ),
        match judge {
            Judge::Model => tell(
                Say::TrafficJudged,
                &[
                    watch.replies.judged,
                    watch.replies.accepted,
                    watch.replies.late,
                    watch.replies.busy,
                ],
            ),
            Judge::All => tell(Say::TrafficBusy, &[watch.replies.busy]),
        },
    ]
}

#[cfg(test)]
mod tests;
