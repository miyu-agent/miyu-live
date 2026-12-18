//! 把一条业务报文（JSON）变成事件。字段的位置以录下来的真实报文为准，见施工单第五节。

mod chat;
mod fields;
mod misc;
mod money;
mod pb;

use serde_json::Value;

use crate::event::{CountKind, Event};

/// 解析时要用到的房间信息。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Context {
    /// 主播的用户编号。
    pub streamer: u64,
    /// 真实房间号。
    pub room_id: u64,
}

/// 解析一条报文的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Parsed {
    /// 变成了这几个事件。
    Events(Vec<Event>),
    /// 认识，但不交出事件（例如榜单、页面提示）。
    Ignored,
    /// 不认识的命令。
    Unknown,
    /// 认识，但缺必要字段，丢掉。
    Failed,
}

/// 命令名：`cmd` 冒号前面的部分。
pub(crate) fn command_name(v: &Value) -> Option<&str> {
    let cmd = v.get("cmd")?.as_str()?;
    cmd.split(':').next().filter(|c| !c.is_empty())
}

/// 认识、但这一步不交出事件的命令。
const IGNORED: &[&str] = &[
    "LOG_IN_NOTICE",
    "ONLINE_RANK_V2",
    "ONLINE_RANK_V3",
    "ONLINE_RANK_TOP3",
    "HOT_ROOM_NOTIFY",
    "POPULAR_RANK_CHANGED",
    "ROOM_REAL_TIME_MESSAGE_UPDATE",
    "STOP_LIVE_ROOM_LIST",
    "DM_INTERACTION",
    "LIKE_INFO_V3_CLICK",
    "ENTRY_EFFECT",
    "WIDGET_BANNER",
    "NOTICE_MSG",
    "USER_TOAST_MSG",
    "USER_TOAST_MSG_V2",
    "SUPER_CHAT_MESSAGE_JPN",
];

/// 解析一条报文。`cmd` 是 [`command_name`] 取出的命令名。
pub(crate) fn parse(cmd: &str, v: &Value, ctx: &Context) -> Parsed {
    let one = |e: Option<Event>| e.map_or(Parsed::Failed, |e| Parsed::Events(vec![e]));
    match cmd {
        "DANMU_MSG" => one(chat::parse(v, ctx).map(Event::Chat)),
        "SEND_GIFT" => one(money::send_gift(v).map(Event::Gift)),
        "SEND_GIFT_V2" => money::send_gift_v2(v),
        "COMBO_SEND" => money::combo_send(v),
        "SUPER_CHAT_MESSAGE" => one(money::super_chat(v).map(Event::SuperChat)),
        "GUARD_BUY" => one(money::guard_buy(v).map(Event::Membership)),
        "INTERACT_WORD" => misc::interact_word(v),
        "INTERACT_WORD_V2" => misc::interact_word_v2(v),
        "LIVE" => Parsed::Events(vec![Event::LiveStart]),
        "PREPARING" => Parsed::Events(vec![Event::LiveEnd]),
        "ONLINE_RANK_COUNT" => misc::count(v, "count", CountKind::OnlineRank),
        "WATCHED_CHANGE" => misc::count(v, "num", CountKind::Watched),
        "LIKE_INFO_V3_UPDATE" => misc::count(v, "click_count", CountKind::Likes),
        c if IGNORED.contains(&c) => Parsed::Ignored,
        _ => Parsed::Unknown,
    }
}

/// 离线解析一条报文的正文（录下来的 JSON），交回命令名和结果。不联网，录音回放和测试用。
#[must_use]
pub fn parse_message(body: &[u8], ctx: &Context) -> (Option<String>, Parsed) {
    let Ok(v) = serde_json::from_slice::<Value>(body) else {
        return (None, Parsed::Failed);
    };
    match command_name(&v) {
        Some(cmd) => (Some(cmd.to_string()), parse(cmd, &v, ctx)),
        None => (None, Parsed::Failed),
    }
}

#[cfg(test)]
mod tests;
