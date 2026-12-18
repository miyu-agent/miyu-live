//! 花钱的事件：礼物、醒目留言、上舰。交出的价格统一是元。
//!
//! 单位：礼物和上舰的价格是金瓜子（1000 金瓜子是 1 元）；醒目留言的价格是元；银瓜子的礼物免费。

use serde_json::Value;

use super::Parsed;
use super::chat::tier;
use super::fields::{data, num, text, text_at};
use super::pb;
use crate::event::{Event, Gift, Membership, SuperChat, User, Yuan};

/// 一条礼物：金瓜子的按单价乘数量算总价，别的（银瓜子）免费。
fn gift(
    user: User,
    name: &str,
    count: u64,
    unit_gold: u64,
    coin: &str,
    combo: Option<&str>,
) -> Option<Gift> {
    if count == 0 {
        return None;
    }
    let paid = coin == "gold" && unit_gold > 0;
    let total = if paid {
        Yuan::from_milli(unit_gold.checked_mul(count)?)
    } else {
        Yuan::default()
    };
    Some(Gift {
        user,
        name: name.to_string(),
        count: u32::try_from(count).ok()?,
        total,
        paid,
        combo_id: combo.filter(|c| !c.is_empty()).map(str::to_string),
    })
}

/// `SEND_GIFT_V2`：`data.pb` 里的 protobuf。录音里核对过的字段：
/// 根上 1 用户编号（匿名时不写）、2 昵称、10 礼物（可以有几个）；
/// 礼物里 1 礼物编号、2 礼物名、3 数量、5 单价（金瓜子）、8 币种、12 连击标识。
pub(crate) fn send_gift_v2(v: &Value) -> Parsed {
    let Some(bytes) = pb::data_pb(v) else {
        return Parsed::Failed;
    };
    let Some(f) = pb::fields(&bytes) else {
        return Parsed::Failed;
    };
    let Some(name) = pb::text(&f, 2) else {
        return Parsed::Failed;
    };
    let uid = pb::num(&f, 1);
    let items = pb::all(&f, 10);
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(g) = pb::fields(item) else {
            return Parsed::Failed;
        };
        let (Some(gift_name), Some(coin)) = (pb::text(&g, 2), pb::text(&g, 8)) else {
            return Parsed::Failed;
        };
        let user = User::new(uid, name.to_string());
        let Some(e) = gift(
            user,
            gift_name,
            pb::num(&g, 3),
            pb::num(&g, 5),
            coin,
            pb::text(&g, 12),
        ) else {
            return Parsed::Failed;
        };
        out.push(Event::Gift(e));
    }
    if out.is_empty() {
        Parsed::Failed
    } else {
        Parsed::Events(out)
    }
}

/// `SEND_GIFT`：JSON 的写法。录音里没有出现，字段照原型和公开资料写。
pub(crate) fn send_gift(v: &Value) -> Option<Gift> {
    let d = data(v)?;
    let user = User::new(num(d, "uid")?, text(d, "uname")?.to_string());
    let count = num(d, "num")?;
    let coin = text(d, "coin_type")?;
    // 有总价就用总价（金瓜子）除回单价，免得打折的礼物算错；没有就用单价。
    let unit = match num(d, "total_coin") {
        Some(total) if total > 0 && count > 0 => total / count,
        _ => num(d, "price")?,
    };
    let combo = text(d, "batch_combo_id").or_else(|| text(d, "combo_id"));
    gift(user, text(d, "giftName")?, count, unit, coin, combo)
}

/// `COMBO_SEND`：一次连击结束时的汇总。录音里没有出现；按公开资料它和每一下的送礼报文重复，
/// 交出来会重复计数，所以这一步只记数、不交事件（见施工单第五节，待定）。
pub(crate) fn combo_send(v: &Value) -> Parsed {
    if data(v).is_some() {
        Parsed::Ignored
    } else {
        Parsed::Failed
    }
}

/// `SUPER_CHAT_MESSAGE`：价格是元。录音里没有出现，字段照原型和公开资料写。
pub(crate) fn super_chat(v: &Value) -> Option<SuperChat> {
    let d = data(v)?;
    let name = text_at(d, "/user_info/uname")?;
    Some(SuperChat {
        user: User::new(num(d, "uid")?, name.to_string()),
        text: text(d, "message")?.to_string(),
        price: Yuan::from_yuan(num(d, "price")?),
        id: num(d, "id")?,
    })
}

/// `GUARD_BUY`：价格是金瓜子，`num` 是月数。录音里没有出现，字段照原型和公开资料写。
pub(crate) fn guard_buy(v: &Value) -> Option<Membership> {
    let d = data(v)?;
    let tier = tier(num(d, "guard_level")?)?;
    Some(Membership {
        user: User::new(num(d, "uid")?, text(d, "username")?.to_string()),
        tier,
        months: u32::try_from(num(d, "num")?).ok()?,
        price: Yuan::from_milli(num(d, "price")?),
    })
}
