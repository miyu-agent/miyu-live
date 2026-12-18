//! 直播间会话的标题（施工 LV-40 补）：清单写了 `sessions` 以后直播会话列进本机的会话列表，开会话时交的是
//! `titles: false`（不自动起标题），核心就拿第一条消息当标题显示。所以会话造出来以后给它起一个固定的标题
//! 「直播间 {房间号}」（照 `Core::language` 挑语言），调核心的 `session.set_meta`（要能力 `sessions.drive`）。
//!
//! 只起一次：新造的会话起；找回的会话（以前的程序造的）没有起过的补起一次。起过没有记在状态目录的 `titled.json`
//! （一个会话一项，照 `intro.rs` 的写法，`intro.json` 不动）。起过以后不再动，主人自己改的标题不会被改回去。没有
//! 状态目录时记不了，只在新造的时候起。被拒的不记，下一次开的时候再试。

use std::path::Path;

use miyu_ext::{Core, CoreError};
use serde_json::{Map, Value, json};

use crate::human::{Say, say};
use crate::scene::Venue;

/// 文件名。
pub const FILE: &str = "titled.json";

fn read(dir: &Path) -> Map<String, Value> {
    std::fs::read_to_string(dir.join(FILE))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default()
}

/// 这个会话起过标题没有。没有状态目录时当作起过（没法记，不能每次开都起一遍）。
#[must_use]
pub fn done(dir: Option<&Path>, session: &str) -> bool {
    let Some(dir) = dir else {
        return true;
    };
    read(dir).get(session) == Some(&Value::Bool(true))
}

/// 记下：这个会话起过标题了。写不成的不报错（下一次开会再起一遍，标题一样，不碍事）。
pub fn record(dir: Option<&Path>, session: &str) {
    let Some(dir) = dir else {
        return;
    };
    let mut all = read(dir);
    all.insert(session.to_string(), Value::Bool(true));
    let temp = dir.join(format!("{FILE}.tmp"));
    if std::fs::write(&temp, Value::Object(all).to_string()).is_ok() {
        let _ = std::fs::rename(&temp, dir.join(FILE));
    }
}

/// 该起的起：新造的（`created`），或者找回的、状态目录 `state` 里没有记过的。起成了记下。
///
/// # Errors
///
/// 核心拒了 `session.set_meta`（旧的核心、能力没批）：交回错误，不记，调用的一方记日志、照常往下开。
pub fn ensure(
    core: &Core,
    venue: &Venue,
    created: bool,
    state: Option<&Path>,
) -> Result<(), CoreError> {
    if !created && done(state, &venue.session) {
        return Ok(());
    }
    let title = say(&core.language(), Say::RoomTitle, &[&venue.room.to_string()]);
    core.call(
        "session.set_meta",
        json!({"session": venue.session, "title": title}),
    )?;
    record(state, &venue.session);
    Ok(())
}

#[cfg(test)]
mod tests;
