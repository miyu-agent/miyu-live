//! 接弹幕的规矩（施工 LV-35 丙、戊）：要不要接一条不付费的观众弹幕由模型判断还是都接，判断时带不带人格，点名叫 AI 的
//! 弹幕先不先判断。量不在这里管：每分钟处理多少条由筛子的预算管（[`crate::settings::Settings::budget`]）。
//!
//! 直播开着时配置推来改了的（核心的 `extension.config`），马上交给记行的那一头（照施工 LV-28 沙盒那条路）：对之后记进
//! 会话的弹幕生效，已经在问判官的照旧。关着时改的，下一次 `on` 照配置。`status` 的那一句也在这里。

use miyu_ext::Core;
use serde_json::{Map, Value, json};

use crate::human::{Say, say};
use crate::settings::{self, Settings};
use crate::stage::Stage;

/// 要不要接一条弹幕。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Judge {
    /// 由模型判断（默认）：每条先问一次判官。
    #[default]
    Model,
    /// 都接：不问，处理到的每一条都交给引擎。
    All,
}

impl Judge {
    /// 配置里的写法；不是这两种的是 `None`。
    #[must_use]
    pub fn from_name(name: &str) -> Option<Judge> {
        match name {
            "model" => Some(Judge::Model),
            "all" => Some(Judge::All),
            _ => None,
        }
    }

    /// 配置和 `status` 的 JSON 里的写法。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Judge::Model => "model",
            Judge::All => "all",
        }
    }
}

/// 接弹幕的规矩。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rules {
    /// 由模型判断还是都接。
    pub judge: Judge,
    /// 判断时把直播会话的人格也交给判官（默认开）。
    pub persona: bool,
    /// 点名叫 AI 的弹幕也先判断（默认开，施工 LV-49 甲；关着时直接接）。
    pub named: bool,
    /// 判断用的模型（施工 LV-49 乙，设置 `judge.model`）：`<供应商>/<模型>` 或 `@<池>`，照原样交给 `model.call` 的 `model`；
    /// 没选的是 `None`，照 Miyu 的设置走旁路请求 `judge`。
    pub model: Option<String>,
    /// 判断时的思考程度（施工 LV-50，设置 `judge.effort`）：所选模型自己的一档的名字，原样交给 `model.call` 的 `effort`；没设的是
    /// `None`，不交（跟随模型的设置）。清单的出厂值是 `off`。
    pub effort: Option<String>,
}

impl Default for Rules {
    fn default() -> Rules {
        Rules {
            judge: Judge::Model,
            persona: true,
            named: true,
            model: None,
            effort: None,
        }
    }
}

/// 推来了改了的配置 `changed`：有接弹幕的规矩那几项之一的，照现在的配置交给记行的那一头（关着的什么都不做）。
pub fn pushed(stage: &Stage, core: &Core, changed: &Map<String, Value>) {
    if settings::rules_changed(changed) {
        stage.set_rules(Settings::from_config(&core.config()).reply);
    }
}

/// `status` 里接弹幕的那几句和 JSON 的 `reply`：「接弹幕：由模型判断」或者「接弹幕：都接」；由模型判断的，后面另起一句说判断
/// 用的模型（没选的是「跟随 Miyu 的设置」，施工 LV-49 乙）和思考程度（没设的是「跟随模型的设置」，施工 LV-50）。选了模型的 JSON 带 `model`；那个模型用不了（`gone`：模型和核心回
/// 的码）的另起一句说明、JSON 带 `model_unavailable`。
#[must_use]
pub fn status(
    language: &str,
    rules: &Rules,
    gone: Option<&(String, String)>,
) -> (Value, Vec<String>) {
    let mut fields = json!({"judge": rules.judge.as_str()});
    if let Some(model) = &rules.model {
        fields["model"] = model.clone().into();
    }
    if let Some(effort) = &rules.effort {
        fields["effort"] = effort.clone().into();
    }
    let mut said = Vec::new();
    match rules.judge {
        Judge::Model => {
            let follow = say(language, Say::JudgeModelFollow, &[]);
            let model = rules.model.as_deref().unwrap_or(&follow);
            let follow = say(language, Say::JudgeEffortFollow, &[]);
            let effort = rules.effort.as_deref().unwrap_or(&follow);
            said.push(say(language, Say::ReplyModel, &[]));
            said.push(say(language, Say::JudgeModel, &[model, effort]));
        }
        Judge::All => said.push(say(language, Say::ReplyAll, &[])),
    }
    if let Some((model, code)) = gone {
        fields["model_unavailable"] = code.clone().into();
        said.push(say(language, Say::JudgeModelGone, &[model, code]));
    }
    (fields, said)
}
