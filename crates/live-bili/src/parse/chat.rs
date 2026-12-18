//! `DANMU_MSG`：弹幕。数据在 `info` 数组里，按下标取。

use serde_json::Value;

use super::Context;
use super::fields::as_u64;
use crate::event::{Badge, Chat, MemberTier, User};

/// 会员等级的数字：1 总督、2 提督、3 舰长；0 和别的是没有。
pub(crate) fn tier(n: u64) -> Option<MemberTier> {
    match n {
        1 => Some(MemberTier::Governor),
        2 => Some(MemberTier::Admiral),
        3 => Some(MemberTier::Captain),
        _ => None,
    }
}

fn badge(v: &Value, ctx: &Context) -> Option<Badge> {
    let a = v.as_array()?;
    let level = u32::try_from(as_u64(a.first()?)?).ok()?;
    let name = a.get(1)?.as_str().filter(|s| !s.is_empty())?.to_string();
    let room = a.get(3).and_then(as_u64);
    let owner = a.get(12).and_then(as_u64);
    let this_room = room == Some(ctx.room_id) || (owner == Some(ctx.streamer) && ctx.streamer != 0);
    Some(Badge {
        name,
        level,
        this_room,
    })
}

/// 解一条弹幕；文字、用户、时间缺了交回 `None`。
pub(crate) fn parse(v: &Value, ctx: &Context) -> Option<Chat> {
    let info = v.get("info")?.as_array()?;
    let meta = info.first()?.as_array()?;
    let text = info.get(1)?.as_str()?.to_string();
    let user = info.get(2)?.as_array()?;
    let id = as_u64(user.first()?)?;
    let name = user.get(1)?.as_str().filter(|s| !s.is_empty())?.to_string();
    let is_moderator = user.get(2).and_then(as_u64) == Some(1);
    let time_ms = i64::try_from(as_u64(meta.get(4)?)?).ok()?;
    let emoticon = meta.get(12).and_then(as_u64) == Some(1);
    Some(Chat {
        user: User::new(id, name),
        text,
        emoticon,
        badge: info.get(3).and_then(|b| badge(b, ctx)),
        member: info.get(7).and_then(as_u64).and_then(tier),
        is_streamer: id != 0 && id == ctx.streamer,
        is_moderator,
        time_ms,
    })
}
