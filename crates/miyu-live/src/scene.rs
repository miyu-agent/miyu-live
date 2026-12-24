//! 调核心、调对话引擎的几件事（施工 LV-10 第三节乙的 1～3 步和关场景），`on`、`off` 和记行的那一头共用。
//!
//! 和对话引擎之间照总线约定（语音仓库 LV-9 第二节）：`bus.call` 名字 `conversation` 的 `scene`、`write`。引擎的错误码
//! 经核心转成 `method_failed`，原来的码在 `data.code` 里（`docs/zh/reference/bus.md`）。

use std::path::Path;
use std::time::Duration;

use miyu_ext::{Core, CoreError};
use serde_json::{Value, json};

use crate::intro;
use crate::lines::OWNER;
use crate::settings::Settings;
use crate::standing::Standing;

/// 对话引擎在总线上的名字。
pub const ENGINE: &str = "conversation";
/// 这个包在总线上提供的名字：引擎把字幕用的事件推给它的 `event`。
pub const STAGE: &str = "stage";
/// 开场景时交给引擎的 `plain_after_ms`：一律是 0（施工 LV-30 乙，LV-35 甲照旧）。普通弹幕交不交给引擎由直播包这一头
/// 判（[`crate::desk`]），交过去的，引擎照自己别的规则马上开一轮。
pub const PLAIN_AFTER_MS: u64 = 0;

/// 一个直播间的会话。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Venue {
    /// 直播间号。
    pub room: u64,
    /// 场所编号 `live:<房间号>`。
    pub id: String,
    /// 会话编号。
    pub session: String,
}

/// 哪一步不成、为什么。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// 对话引擎的包没有装或者没有就绪（总线上没有 `conversation`，或者它的方法还没登记）。
    NoEngine,
    /// 对话引擎正被别的包占着（`busy`）。
    Busy,
    /// 对话引擎太旧，不支持禁词：带着禁词开场景回 `bad_params`，或者开完以后 `conversation.status` 的 `banned` 个数
    /// 对不上（旧的引擎不检查多出来的字段、悄悄忽略了词表）。
    TooOldForBanned,
    /// 对话引擎太旧，不认 `plain_after_ms`：带着它开场景回 `bad_params`，或者开完以后 `conversation.status` 的
    /// `plain_after_ms` 不等于交过去的 [`PLAIN_AFTER_MS`]（旧的引擎没有这个字段，照它自己的默认等）。
    TooOldForRest,
    /// 核心或者引擎拒了：哪个调用、原因码、说明。
    Core {
        /// 调的方法。
        method: String,
        /// 原因码（引擎的码优先）。
        code: String,
        /// 说明。
        message: String,
    },
}

/// 错误的原因码：经总线转来的取 `data.code`（引擎自己的码），不然取核心的 `reason`。
#[must_use]
pub fn code(error: &CoreError) -> String {
    error.data["code"]
        .as_str()
        .or(error.reason.as_deref())
        .unwrap_or("error")
        .to_string()
}

fn refused(method: &str, error: &CoreError) -> Refused {
    match code(error).as_str() {
        // 前四个是核心回的（逐个对过核心的源码，施工 LV-66）：程序没连着、方法还没登记、没有包提供、那一版没有交出来。
        // `not_ready` 是引擎自己的码：引擎还没起来（LV-9 第六节「总线约定里我补充的细节」第 1 条）。
        "program_not_running" | "unregistered" | "no_provider" | "not_exported" | "not_ready" => {
            Refused::NoEngine
        }
        "busy" => Refused::Busy,
        other => Refused::Core {
            method: method.to_string(),
            code: other.to_string(),
            message: error.message.clone(),
        },
    }
}

/// 交场景被拒是不是因为直播会话没有了（被删了，引擎订阅不上它）。
#[must_use]
pub fn session_gone(why: &Refused) -> bool {
    matches!(why, Refused::Core { code, .. } if code == crate::desk::GONE)
}

/// 调对话引擎的一个方法。
///
/// # Errors
///
/// 核心或者引擎拒了。
pub fn engine(core: &Core, method: &str, params: &Value) -> Result<Value, CoreError> {
    core.call(
        "bus.call",
        json!({"name": ENGINE, "method": method, "params": params}),
    )
}

/// 第 1 步：找回或者造直播间的会话（群，沙盒照配置，不显示图片，不自动起标题，带配置的人格和预设）；新造的记一次
/// 直播的说明，找回的里面记着的不是现在这一版的补记一次（施工 LV-39，记到哪一版在状态目录 `state` 里）。交回会话和
/// 它是不是新造的（起标题看它，施工 LV-40 补，[`crate::title`]）。
///
/// # Errors
///
/// 核心拒了。
pub fn open(
    core: &Core,
    room: u64,
    settings: &Settings,
    state: Option<&Path>,
    standing: &Standing,
) -> Result<(Venue, bool), Refused> {
    let venue = format!("live:{room}");
    // 沙盒照配置（找回会话时核心对比记下的，不一样的自己记一条策略变了）；直播会话的标题没人看，不自动起（施工 LV-13）。
    let mut params = json!({"venue": venue, "kind": "group", "images": false,
                            "sandbox": settings.sandbox, "titles": false});
    if !settings.persona.is_empty() {
        params["persona"] = settings.persona.clone().into();
    }
    if !settings.preset.is_empty() {
        params["preset"] = settings.preset.clone().into();
    }
    let opened = core
        .call("venue.session", params)
        .map_err(|error| refused("venue.session", &error))?;
    let session = opened["session"].as_str().unwrap_or_default().to_string();
    let created = opened["created"] == true;
    if created || !intro::current(state, &session) {
        // 带 `keep` 记（施工 LV-56，核心 KF-1），旧核心退回不带的。
        standing
            .note(core, &session)
            .map_err(|error| refused("session.note", &error))?;
        intro::record(state, &session, standing.kept(&session));
    } else if intro::kept(state, &session) {
        // 以前带着 `keep` 记过的：压缩、清空以后核心补，不再自己补（施工 LV-74）。
        standing.remember(&session);
    }
    Ok((
        Venue {
            room,
            id: venue,
            session,
        },
        created,
    ))
}

/// 禁词交给引擎的上限（总线约定，语音仓库 LV-9 第二节，LV-14 加的）：最多几个词。
pub const BANNED_MAX: usize = 2000;
/// 一个禁词最多几个字（去掉两头空白以后数）。
pub const BANNED_WORD_MAX: usize = 64;

/// 禁词超了约定的上限。只说是哪一条、第几个，不带词本身。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TooMuch {
    /// 词太多：一共几个。
    Words(usize),
    /// 第几个词（从 1 数）太长。
    Long(usize),
}

/// 查词表（已经去掉两头空白、丢掉空的）合不合约定的上限；超了不截断，交回超的是哪一条（施工 LV-15 第二节第 1 条）。
///
/// # Errors
///
/// 超了上限。
pub fn check_banned(words: &[String]) -> Result<(), TooMuch> {
    if words.len() > BANNED_MAX {
        return Err(TooMuch::Words(words.len()));
    }
    match words
        .iter()
        .position(|word| word.trim().chars().count() > BANNED_WORD_MAX)
    {
        Some(index) => Err(TooMuch::Long(index + 1)),
        None => Ok(()),
    }
}

/// 第 2、3 步：把会话交给对话引擎（带上禁词，空的不带；`plain_after_ms` 总是带 [`PLAIN_AFTER_MS`]，施工 LV-30 乙），
/// 把它交回的场所插件报给核心。交回 AI 的几个叫法（给筛子）。引擎的 `speak_max_ms` 不带（施工 LV-28 甲拿掉了「每次
/// 最多说多久」，引擎就不限）。
///
/// 开完场景先查一次 `conversation.status`：带了禁词的，`banned` 个数对不上（旧的引擎不认这一格、悄悄忽略了）算引擎
/// 太旧，不支持禁词；`plain_after_ms` 不是 0（旧的引擎没有这个字段）算引擎太旧，不认 `plain_after_ms`；两个都对不上
/// 的报禁词那一种。回 `bad_params` 也算太旧（带了禁词的算禁词那一种，别的算 `plain_after_ms` 那一种）。不去掉哪一格
/// 重试，那样它就悄悄失效了（施工 LV-15 第二节第 2 条、LV-18 甲）。
///
/// # Errors
///
/// 引擎没有、被占着、拒了、太旧；核心拒了插件。第二个值说场景是不是已经交过去了（交过去的由调用的一方决定收不收回）。
pub fn hand_over(
    core: &Core,
    venue: &Venue,
    banned: &[String],
) -> Result<Vec<String>, (Refused, bool)> {
    let mut params = json!({"on": true, "venue": venue.id, "session": venue.session, "owner": OWNER,
                            "notify": STAGE, "plain_after_ms": PLAIN_AFTER_MS});
    if !banned.is_empty() {
        params["banned"] = banned.into();
    }
    // 能给画面（施工 LV-80）：引擎开一轮以前来问 `stage.look`。设置里关着的不写这一格。
    if Settings::from_config(&core.config()).screen {
        params["look"] = true.into();
    }
    let answer = engine(core, "scene", &params).map_err(|error| match code(&error).as_str() {
        "bad_params" if !banned.is_empty() => (Refused::TooOldForBanned, false),
        "bad_params" => (Refused::TooOldForRest, false),
        _ => (refused("conversation.scene", &error), false),
    })?;
    let status = engine(core, "status", &json!({}))
        .map_err(|error| (refused("conversation.status", &error), true))?;
    if !banned.is_empty() && status["banned"].as_u64() != u64::try_from(banned.len()).ok() {
        return Err((Refused::TooOldForBanned, true));
    }
    if status["plain_after_ms"].as_u64() != Some(PLAIN_AFTER_MS) {
        return Err((Refused::TooOldForRest, true));
    }
    let strings = |key: &str| -> Vec<String> {
        answer[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect()
    };
    core.call(
        "venue.plugins",
        json!({"venue": venue.id, "on": strings("plugins")}),
    )
    .map_err(|error| (refused("venue.plugins", &error), true))?;
    Ok(strings("names"))
}

/// 不交场景的时候要 AI 的几个叫法（给筛子；自己连、还不知道在不在播时用，施工 LV-64）：`conversation.status` 的 `names`
/// （总线约定：同 `conversation.scene` 的回应）。
///
/// # Errors
///
/// 引擎没有、拒了。
pub fn names(core: &Core) -> Result<Vec<String>, Refused> {
    let status = engine(core, "status", &json!({}))
        .map_err(|error| refused("conversation.status", &error))?;
    Ok(status["names"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect())
}

/// 问引擎「场景还在不在」最多等多久（施工 LV-67）：引擎只读内存，平常不到一毫秒；到时候没答的当它一时忙，下一次再问。
pub const ASK_WAIT: Duration = Duration::from_secs(3);

/// 引擎是不是明说它手里没有场景（`conversation.status` 的 `scene` 是 `null`，施工 LV-67）。交着场景的时候问：重启过、场景的
/// 会话被删了都是这样。没连着、方法还没登记、到时候没答、没有这一格的都不算；在别的场所手里的也不算。
#[must_use]
pub fn vacant(core: &Core) -> bool {
    core.call_within(
        "bus.call",
        json!({"name": ENGINE, "method": "status", "params": {}}),
        ASK_WAIT,
    )
    .is_ok_and(|status| status.get("scene").is_some_and(Value::is_null))
}

/// 总线上的名字（`bus.list`、`bus.changed`、订阅 `bus` 的回应的 `names`）里，对话引擎就绪了没有。
#[must_use]
pub fn ready(names: &Value) -> bool {
    names
        .as_array()
        .into_iter()
        .flatten()
        .any(|entry| entry["name"] == ENGINE && entry["ready"] == true)
}

/// 关场景（`conversation.scene` 的 `on` 假）。会话留着。
///
/// # Errors
///
/// 引擎拒了、没有了。
pub fn close(core: &Core, venue: &Venue) -> Result<(), Refused> {
    engine(
        core,
        "scene",
        &json!({"on": false, "venue": venue.id, "session": venue.session, "owner": OWNER}),
    )
    .map(drop)
    .map_err(|error| refused("conversation.scene", &error))
}

#[cfg(test)]
mod tests;
