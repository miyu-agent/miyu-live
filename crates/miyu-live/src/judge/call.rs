//! 判官调核心的那一半（施工 LV-31 丙第 5 条）：`venue.records` 拿记录和这一批，`persona.read` 读人格的说明，`model.call`
//! 问判官，读回答、算分交给纯的那一半（[`Referee::read`]、[`Referee::settle`]）。
//!
//! - 记录：这一批第一行调一次 `venue.records`（`count` 照 `judge.records`，`grow` 照 im 取它的两倍、`count + grow` 不过
//!   100），交回的 `records` 是第一行之前的记录、`current` 是第一行；后面每一行各调一次（`count` 1），只取 `current`。一批
//!   n 行一共调 n 次。几行的 `current` 一行一条接起来。
//! - 人格：`judge.persona` 开着、交了人格编号的，调 `persona.read {persona, prompt: "persona"}`；拒了、没写的不带，照样问。
//! - 问判官：`model.call`，`purpose: "live-judge"`（用量页上和 im 的判官分开）；没有指定模型的写 `side: "judge"` 和直播会话，指定了的只写 `model`；另带
//!   `effort`：设置 `judge.effort` 的值原样交（施工 LV-50，出厂是 `off`，关掉思考），没设的（跟随模型的设置）不交。核心回
//!   `bad_params` 的去掉 `effort` 再问一次（不算一次重试），这一次没有再回 `bad_params` 的记下这个核心不认，之后不再带。
//! - 时限：从开始算一整次最多 `judge.timeout`（几次调用一起算），问判官的每一次最多 `judge.attempt_timeout`；只在回答读不
//!   出来时重问，最多 `judge.retries` 次（照 im）。

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use miyu_chat::{JudgeMessage, JudgeRole, Judgement, Route};
use miyu_ext::{Core, CoreError};
use serde_json::{Value, json};

use super::{Outcome, Referee, Unjudged, Weighed};

/// `model.call` 的用途，同清单 `[[purpose]] id`。
pub const PURPOSE: &str = "live-judge";
/// `model.call` 的旁路请求，同清单 `[[side]] id`。
pub const SIDE: &str = "judge";
/// 核心不认参数时的原因码。
const BAD_PARAMS: &str = "bad_params";
/// `venue.records` 收的 `count + grow` 的上限。
const RECORDS_MAX: usize = 100;

/// 问判官要的：直播会话、人格编号、指定的模型、思考程度。
#[derive(Debug, Clone, Copy, Default)]
pub struct Call<'a> {
    /// 直播会话的编号。
    pub session: &'a str,
    /// 直播会话用的人格的编号；没有人格的是 `None`。
    pub persona: Option<&'a str>,
    /// 外面指定的模型（`<供应商>/<模型>` 或 `@<池>`）；`None` 的照出厂参数的 `judge.model`，那里也没有的走旁路请求。
    pub model: Option<&'a str>,
    /// 交给 `model.call` 的 `effort`（设置 `judge.effort` 原样的字，施工 LV-50）；`None` 是不交（跟随模型的设置）。
    pub effort: Option<&'a str>,
}

impl Referee {
    /// 判这一批：路不是 `Judge` 的不问（[`Unjudged::NotAsked`]）；别的拿记录、读人格、问判官、读回答、算分。判不了的
    /// （记录、人格以外的调用被拒，超时，读不出）照 [`Referee::settle`] 下结论。
    pub fn judge(&self, core: &Core, call: &Call<'_>, weighed: &Weighed) -> Outcome {
        let start = Instant::now();
        let finish = |answer: Result<Judgement, Unjudged>, tries: u32, model: Option<String>| {
            let mut outcome = self.settle(weighed, answer);
            outcome.tries = tries;
            outcome.model = model;
            outcome.millis = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
            outcome
        };
        if weighed.route != Route::Judge {
            return finish(Err(Unjudged::NotAsked), 0, None);
        }
        let deadline = start + millis(self.params.judge.timeout);
        let (records, current) = match self.records(core, call.session, &weighed.seqs, deadline) {
            Ok(both) => both,
            Err(why) => return finish(Err(why), 0, None),
        };
        let persona = self.persona(core, call.persona, deadline);
        let messages = self.messages(persona, records, current);
        let (answer, tries, model) = self.ask(core, call, &messages, deadline);
        finish(answer, tries, model)
    }

    /// 记录和这一批：见模块的说明。
    fn records(
        &self,
        core: &Core,
        session: &str,
        seqs: &[u64],
        deadline: Instant,
    ) -> Result<(String, String), Unjudged> {
        let Some((&first, rest)) = seqs.split_first() else {
            return Err(Unjudged::NotAsked);
        };
        let count = self.params.judge.records;
        let mut params = json!({"session": session, "msg": first, "count": count});
        let grow = (2 * count).min(RECORDS_MAX.saturating_sub(count));
        if grow > 0 {
            params["grow"] = json!(grow);
        }
        let answer = call_by(core, "venue.records", params, deadline)?;
        let records = text(&answer, "records");
        let mut current = text(&answer, "current");
        for &seq in rest {
            let params = json!({"session": session, "msg": seq, "count": 1});
            let answer = call_by(core, "venue.records", params, deadline)?;
            if !current.is_empty() && !current.ends_with('\n') {
                current.push('\n');
            }
            current.push_str(&text(&answer, "current"));
        }
        Ok((records, current))
    }

    /// 人格的说明：见模块的说明。
    fn persona(&self, core: &Core, persona: Option<&str>, deadline: Instant) -> Option<String> {
        let persona = persona.filter(|_| self.params.judge.persona)?;
        let params = json!({"persona": persona, "prompt": "persona"});
        let answer = call_by(core, "persona.read", params, deadline).ok()?;
        answer["text"]
            .as_str()
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    }

    /// 问判官，读回答：交回回答（或者判不了的原因）、问了几次、回答的模型。
    fn ask(
        &self,
        core: &Core,
        call: &Call<'_>,
        messages: &[JudgeMessage],
        deadline: Instant,
    ) -> (Result<Judgement, Unjudged>, u32, Option<String>) {
        let judge = &self.params.judge;
        let messages: Vec<Value> = messages
            .iter()
            .map(|message| {
                let role = match message.role {
                    JudgeRole::System => "system",
                    JudgeRole::User => "user",
                };
                json!({"role": role, "text": message.text})
            })
            .collect();
        let mut params = json!({"purpose": PURPOSE, "messages": messages});
        if judge.max_tokens > 0 {
            params["max_tokens"] = json!(judge.max_tokens);
        }
        if let Some(model) = call.model.or(judge.model.as_deref()) {
            params["model"] = json!(model);
        } else {
            params["side"] = json!(SIDE);
            params["session"] = json!(call.session);
        }
        let attempt = millis(judge.attempt_timeout);
        let (mut tries, mut model, mut why) = (0, None, Unjudged::Timeout);
        while tries <= judge.retries {
            if deadline.saturating_duration_since(Instant::now()).is_zero() {
                why = Unjudged::Timeout;
                break;
            }
            tries += 1;
            let reply = match self.model_call(core, &params, call.effort, (attempt, deadline)) {
                Ok(reply) => reply,
                Err(error) => {
                    why = error;
                    break;
                }
            };
            let (provider, name) = (reply["provider"].as_str(), reply["model"].as_str());
            if let (Some(provider), Some(name)) = (provider, name) {
                model = Some(format!("{provider}/{name}"));
            }
            match self.read(reply["text"].as_str().unwrap_or_default()) {
                Ok(judgement) => return (Ok(judgement), tries, model),
                Err(unreadable) => why = Unjudged::Unreadable(unreadable),
            }
        }
        (Err(why), tries, model)
    }

    /// 问一次 `model.call`：设了思考程度 `effort` 的带着它（这个核心还没拒过这一格的话）；回 `bad_params` 的去掉它再问一次。
    /// 没设的不带。
    fn model_call(
        &self,
        core: &Core,
        params: &Value,
        effort: Option<&str>,
        (attempt, deadline): (Duration, Instant),
    ) -> Result<Value, Unjudged> {
        let wait = || attempt.min(deadline.saturating_duration_since(Instant::now()));
        let Some(effort) = effort.filter(|_| self.effort.load(Ordering::SeqCst)) else {
            return call_within(core, "model.call", params.clone(), wait());
        };
        let mut with = params.clone();
        with["effort"] = json!(effort);
        match call_within(core, "model.call", with, wait()) {
            Err(Unjudged::Refused(reason)) if reason == BAD_PARAMS => {
                let again = call_within(core, "model.call", params.clone(), wait());
                if !matches!(&again, Err(Unjudged::Refused(reason)) if reason == BAD_PARAMS) {
                    self.effort.store(false, Ordering::SeqCst);
                }
                again
            }
            other => other,
        }
    }
}

/// 调一个方法，最多等到 `deadline`；已经过了的不调，算超时。
fn call_by(core: &Core, method: &str, params: Value, deadline: Instant) -> Result<Value, Unjudged> {
    call_within(
        core,
        method,
        params,
        deadline.saturating_duration_since(Instant::now()),
    )
}

/// 调一个方法，最多等 `wait`；`wait` 是 0 的不调，算超时。
fn call_within(
    core: &Core,
    method: &str,
    params: Value,
    wait: Duration,
) -> Result<Value, Unjudged> {
    if wait.is_zero() {
        return Err(Unjudged::Timeout);
    }
    core.call_within(method, params, wait)
        .map_err(|error| unjudged(&error))
}

/// 核心的错误：有原因码的是拒了；开发包等不到回答时交的错误既没有原因码也没有 JSON-RPC 的码，算超时。
fn unjudged(error: &CoreError) -> Unjudged {
    match (&error.reason, error.code) {
        (Some(reason), _) => Unjudged::Refused(reason.clone()),
        (None, None) => Unjudged::Timeout,
        (None, Some(code)) => Unjudged::Refused(code.to_string()),
    }
}

/// 回应里的一格字；没有的是空的。
fn text(answer: &Value, key: &str) -> String {
    answer[key].as_str().unwrap_or_default().to_string()
}

/// 参数里的毫秒数换成时长；负的当 0。
fn millis(value: i64) -> Duration {
    Duration::from_millis(u64::try_from(value).unwrap_or(0))
}

#[cfg(test)]
mod tests;
