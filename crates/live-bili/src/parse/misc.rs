//! 进场、关注、分享，和在线人数这一类的数值。

use serde_json::Value;

use super::Parsed;
use super::fields::{data, num, text};
use super::pb;
use crate::event::{CountKind, Event, User};

fn interact(id: u64, name: &str, msg_type: u64) -> Parsed {
    let user = User::new(id, name.to_string());
    match msg_type {
        1 => Parsed::Events(vec![Event::Enter(user)]),
        // 2 关注、4 特别关注、5 互相关注，都算关注。
        2 | 4 | 5 => Parsed::Events(vec![Event::Follow(user)]),
        3 => Parsed::Events(vec![Event::Share(user)]),
        _ => Parsed::Ignored,
    }
}

/// `INTERACT_WORD`：JSON 的老写法（录音里没有出现，照公开资料写）。
pub(crate) fn interact_word(v: &Value) -> Parsed {
    let Some(d) = data(v) else {
        return Parsed::Failed;
    };
    match (num(d, "uid"), text(d, "uname"), num(d, "msg_type")) {
        (Some(id), Some(name), Some(t)) => interact(id, name, t),
        _ => Parsed::Failed,
    }
}

/// `INTERACT_WORD_V2`：`data.pb` 里的 protobuf。字段 1 用户编号（匿名时不写，就是 0）、2 昵称、5 类型。
pub(crate) fn interact_word_v2(v: &Value) -> Parsed {
    let Some(bytes) = pb::data_pb(v) else {
        return Parsed::Failed;
    };
    let Some(f) = pb::fields(&bytes) else {
        return Parsed::Failed;
    };
    match pb::text(&f, 2) {
        Some(name) => interact(pb::num(&f, 1), name, pb::num(&f, 5)),
        None => Parsed::Failed,
    }
}

/// 只带一个数的命令：`data` 里的 `key`。
pub(crate) fn count(v: &Value, key: &str, kind: CountKind) -> Parsed {
    match data(v).and_then(|d| num(d, key)) {
        Some(value) => Parsed::Events(vec![Event::Count { kind, value }]),
        None => Parsed::Failed,
    }
}
