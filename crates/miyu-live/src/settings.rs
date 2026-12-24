//! 这个包的配置（清单里的 `live.*`，都可以不设）：直播间号；`reply` 一节（接弹幕）的要不要接、每分钟处理的弹幕，
//! `judge` 一节（由模型判断时）的判断时带不带人格、点名的先不先判断；`chat` 一节（礼物和禁词）的致谢门槛、禁词；
//! `session` 一节（直播会话）的对话模型（施工 LV-65）、人格、预设、沙盒开关（施工 LV-27：分了节，键是 `live.<节>.<名字>`；以前平铺的
//! `live.rest` 这类旧键不认）。施工 LV-28 拿掉了「每次最多说多久」，配置里还留着的 `live.pace.say_max` 不读；施工 LV-30
//! 拿掉了「回答之间的间隔」，留着的 `live.pace.rest` 也不读；施工 LV-35 拿掉了「话多话少」、把「每分钟给 AI 看的弹幕」
//! 挪进了「接弹幕」，留着的 `live.pace.talk`、`live.pace.budget` 都不读。
//!
//! 配置在握手时交过来、改了推送过来（开发包的 `Core::config` 总是最新的），开的时候读一次；直播开着时沙盒开关改了，
//! 马上改直播会话的（施工 LV-28 乙，[`crate::sandbox`]），对话模型改了也是（施工 LV-65，[`crate::model`]），接弹幕的规矩改了马上交给记行的那一头（施工 LV-35 丙，
//! [`crate::reply`]），每分钟处理的弹幕改了马上换筛子的预算（施工 LV-41 乙），直播间号改了马上换、清空了马上关、
//! 填上了马上开（施工 LV-40 甲，[`crate::auto`]），别的项照旧等下一次开。登录凭据不是配置，存在状态目录的文件里（[`crate::accounts`]）。

use live_event::Yuan;
use live_sieve::{Budget, Config};
use serde_json::{Map, Value};

use crate::reply::{Judge, Rules};

/// 字幕每行最多多少个汉字的宽度的默认值（施工 LV-44 戊）。
pub const SUBTITLE_WIDTH: u64 = 20;

/// 配置键的前缀（同清单 `[package] prefix`）。
pub const PREFIX: &str = "live";

/// 包的配置。登录凭据不在配置里（存在状态目录的文件里，见 [`crate::accounts`]）。
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// 直播间号；没填、不是正整数的是 `None`。
    pub room: Option<u64>,
    /// 直播会话用的对话模型（`<供应商>/<模型>` 或 `@<池>`，施工 LV-65）；没选的是 `None`，跟随默认的对话模型。
    pub model: Option<String>,
    /// 会话用的人格，空的照核心的默认。
    pub persona: String,
    /// 会话用的预设，空的照核心的默认。
    pub preset: String,
    /// 每分钟最多处理几条不付费的弹幕（筛子的预算，超出的丢掉）：默认 6（施工 LV-48 丙从 8 改的，暂定）。
    pub budget: u64,
    /// 礼物合计到几元单独谢：默认 1。
    pub thank_from: f64,
    /// 禁词。
    pub banned: Vec<String>,
    /// 直播会话的沙盒开关：默认关着（施工 LV-13 第二节甲是开着；施工 LV-41 己项目主人定直播会话照开放权限用）。
    pub sandbox: bool,
    /// 接弹幕的规矩（施工 LV-35 丙）：默认由模型判断、带人格、点名的也先判断（施工 LV-49 甲）。
    pub reply: Rules,
    /// 字幕每行最多多少个汉字的宽度，0 是不断行（施工 LV-44 戊）：默认 [`SUBTITLE_WIDTH`]。
    pub subtitle_width: u64,
    /// 让 AI 看直播画面（施工 LV-80）：默认开。
    pub screen: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            room: None,
            model: None,
            persona: String::new(),
            preset: String::new(),
            budget: 6,
            thank_from: 1.0,
            banned: Vec::new(),
            sandbox: false,
            reply: Rules::default(),
            subtitle_width: SUBTITLE_WIDTH,
            screen: true,
        }
    }
}

/// 各项在前缀后面的名字（清单里分了节的写成 `<节>.<名字>`）。
const ROOM: &str = "room";
const JUDGE: &str = "reply.judge";
const BUDGET: &str = "reply.budget";
const JUDGE_PERSONA: &str = "judge.persona";
const JUDGE_NAMED: &str = "judge.named";
const JUDGE_MODEL: &str = "judge.model";
const JUDGE_EFFORT: &str = "judge.effort";
const THANK_FROM: &str = "chat.thank_from";
const BANNED: &str = "chat.banned";
const MODEL: &str = "session.model";
const PERSONA: &str = "session.persona";
const PRESET: &str = "session.preset";
const SANDBOX: &str = "session.sandbox";
const SCREEN: &str = "session.screen";
const SUBTITLE_WIDTH_KEY: &str = "subtitle.width";

fn key(name: &str) -> String {
    format!("{PREFIX}.{name}")
}

/// 推来的改了的配置（`extension.config` 的 `keys`）里有没有沙盒开关这一项。
#[must_use]
pub fn sandbox_changed(changed: &Map<String, Value>) -> bool {
    changed.contains_key(&key(SANDBOX))
}

/// 推来的改了的配置里有没有「让 AI 看直播画面」这一项（施工 LV-80）。
#[must_use]
pub fn screen_changed(changed: &Map<String, Value>) -> bool {
    changed.contains_key(&key(SCREEN))
}

/// 推来的改了的配置里有没有直播会话的对话模型这一项（施工 LV-65：开着时当场给直播会话设上）。
#[must_use]
pub fn model_changed(changed: &Map<String, Value>) -> bool {
    changed.contains_key(&key(MODEL))
}

/// 推来的改了的配置里有没有接弹幕的规矩那几项之一（要不要接、判断时带人格、点名的先判断、判断用的模型、思考程度）。
#[must_use]
pub fn rules_changed(changed: &Map<String, Value>) -> bool {
    [JUDGE, JUDGE_PERSONA, JUDGE_NAMED, JUDGE_MODEL, JUDGE_EFFORT]
        .iter()
        .any(|name| changed.contains_key(&key(name)))
}

/// 推来的改了的配置里有没有字幕的宽度这一项（施工 LV-44 戊：下一次写字幕文件起照新的）。
#[must_use]
pub fn subtitle_changed(changed: &Map<String, Value>) -> bool {
    changed.contains_key(&key(SUBTITLE_WIDTH_KEY))
}

/// 推来的改了的配置里有没有每分钟处理的弹幕这一项（施工 LV-41 乙：开着时马上换筛子的预算）。
#[must_use]
pub fn budget_changed(changed: &Map<String, Value>) -> bool {
    changed.contains_key(&key(BUDGET))
}

/// 推来的改了的配置里有没有直播间号这一项（施工 LV-40 甲：改了马上换、清空了马上关、填上了马上开）。
#[must_use]
pub fn room_changed(changed: &Map<String, Value>) -> bool {
    changed.contains_key(&key(ROOM))
}

/// 照文字解析直播间号：正整数才算。
#[must_use]
pub fn room(text: &str) -> Option<u64> {
    text.trim().parse::<u64>().ok().filter(|room| *room > 0)
}

impl Settings {
    /// 照核心交来的配置读；类型不对的照默认。
    #[must_use]
    pub fn from_config(config: &Map<String, Value>) -> Settings {
        let defaults = Settings::default();
        let text = |name: &str| {
            config
                .get(&key(name))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_string()
        };
        let flag = |name: &str, default: bool| {
            config
                .get(&key(name))
                .and_then(Value::as_bool)
                .unwrap_or(default)
        };
        let banned = config
            .get(&key(BANNED))
            .and_then(Value::as_array)
            .map(|words| {
                words
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|word| !word.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        Settings {
            room: room(&text(ROOM)),
            model: Some(text(MODEL)).filter(|model| !model.is_empty()),
            persona: text(PERSONA),
            preset: text(PRESET),
            budget: config
                .get(&key(BUDGET))
                .and_then(Value::as_u64)
                .filter(|budget| *budget > 0)
                .unwrap_or(defaults.budget),
            thank_from: config
                .get(&key(THANK_FROM))
                .and_then(Value::as_f64)
                .filter(|yuan| yuan.is_finite() && *yuan >= 0.0)
                .unwrap_or(defaults.thank_from),
            banned,
            sandbox: flag(SANDBOX, defaults.sandbox),
            reply: Rules {
                judge: config
                    .get(&key(JUDGE))
                    .and_then(Value::as_str)
                    .and_then(Judge::from_name)
                    .unwrap_or(defaults.reply.judge),
                persona: flag(JUDGE_PERSONA, defaults.reply.persona),
                named: flag(JUDGE_NAMED, defaults.reply.named),
                model: Some(text(JUDGE_MODEL)).filter(|model| !model.is_empty()),
                // 没有值是跟随模型的设置（核心 PC-5：unset 以后就没有这个值）；写法照核心查过的，空的当没有。
                effort: Some(text(JUDGE_EFFORT)).filter(|effort| !effort.is_empty()),
            },
            subtitle_width: config
                .get(&key(SUBTITLE_WIDTH_KEY))
                .and_then(Value::as_u64)
                .unwrap_or(defaults.subtitle_width),
            screen: flag(SCREEN, defaults.screen),
        }
    }

    /// 筛子的配置：这几项照配置，`names` 是对话引擎交回的 AI 的几个叫法，其余照筛子的默认。
    #[must_use]
    pub fn sieve(&self, names: Vec<String>) -> Config {
        let defaults = Config::default();
        // 千分之一元；配置的上限是 100000 元，不会溢出。
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let milli = (self.thank_from * 1000.0).round() as u64;
        Config {
            names,
            banned: self.banned.clone(),
            thank_from: Yuan::from_milli(milli),
            plain: Budget {
                per_minute: self.budget,
                ..defaults.plain
            },
            ..defaults
        }
    }
}

#[cfg(test)]
mod tests;
