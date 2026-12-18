//! 判官调核心的那一半（施工 LV-31 验收第 5、6 条）：假核心收到的 `venue.records`、`persona.read`、`model.call` 的参数和
//! 次数，指定模型，`bad_params` 以后去掉 `effort`，核心拒了、超时、读不出。

use std::time::Duration;

use miyu_chat::{Route, Unreadable};
use miyu_ext::FakeCore;
use serde_json::{Value, json};

use super::super::{Batch, Referee, Row, Unjudged, Weighed};
use super::Call;
use crate::testing::{calls, rig};

/// 此刻（Unix 毫秒）。
const NOW: u64 = 1_700_000_100_000;

/// 五维都是 7、该接。
const YES: &str = r#"{"relevance": 7, "willingness": 7, "social": 7, "timing": 7, "continuity": 7, "should_reply": true, "to_bot": false, "substance": true, "severity": 0, "reason": "观众在问问题"}"#;

/// 直播会话 `s1`、人格 `p1`、没有指定模型、思考程度是出厂的 `off`。
const CALL: Call<'static> = Call {
    session: "s1",
    persona: Some("p1"),
    model: None,
    effort: Some("off"),
};

fn weighed(referee: &Referee, named: bool) -> Weighed {
    let rows = [
        Row {
            seq: 11,
            sender: "live:u1".to_string(),
            named: false,
            hollow: false,
        },
        Row {
            seq: 12,
            sender: "live:u2".to_string(),
            named,
            hollow: false,
        },
    ];
    referee
        .weigh(&Batch {
            venue: "live:90001",
            rows: &rows,
            turns: &[],
            now: NOW,
        })
        .unwrap()
}

/// 假核心：`venue.records` 交「之前」一行和「这一条」一行（带着序号），`persona.read` 交一段人设，`model.call` 交 `text`。
fn core_answering(text: &'static str) -> (FakeCore, miyu_ext::Core) {
    let (core, client) = rig();
    core.answer("venue.records", |params| {
        Ok(json!({"records": format!("[r] before {}\n", params["msg"]),
                  "current": format!("[c] row {}", params["msg"]), "count": 1}))
    });
    core.answer("persona.read", |_| {
        Ok(json!({"text": "A cheerful voice.", "version": null}))
    });
    core.answer("model.call", move |_| {
        Ok(json!({"text": text, "provider": "p", "model": "m", "usage": {}}))
    });
    (core, client)
}

/// 假核心收到的某个方法的参数，照先后。
fn sent(core: &FakeCore, method: &str) -> Vec<Value> {
    calls(core)
        .into_iter()
        .filter(|(name, _)| name == method)
        .map(|(_, params)| params)
        .collect()
}

fn refused(reason: &str) -> Value {
    json!({"code": -32602, "message": "refused", "data": {"reason": reason}})
}

/// 没有指定模型：`purpose`、`side`、`session`、`effort`，`messages` 两条、键是 `role` 和 `text`；`venue.records` 这一批两行
/// 调两次，`persona.read` 一次。
#[test]
fn the_judge_is_asked_through_the_side_request() {
    let referee = Referee::load().unwrap();
    let (core, client) = core_answering(YES);
    let outcome = referee.judge(&client, &CALL, &weighed(&referee, false));
    assert!(outcome.speak);
    assert_eq!((outcome.tries, outcome.model.as_deref()), (1, Some("p/m")));

    assert_eq!(
        sent(&core, "venue.records"),
        [
            json!({"session": "s1", "msg": 11, "count": 20, "grow": 40}),
            json!({"session": "s1", "msg": 12, "count": 1}),
        ]
    );
    assert_eq!(
        sent(&core, "persona.read"),
        [json!({"persona": "p1", "prompt": "persona"})]
    );
    let asked = sent(&core, "model.call");
    assert_eq!(asked.len(), 1);
    let params = &asked[0];
    let mut keys: Vec<&str> = params
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["effort", "messages", "purpose", "session", "side"]);
    assert_eq!(params["purpose"], "live-judge");
    assert_eq!(params["side"], "judge");
    assert_eq!(params["session"], "s1");
    assert_eq!(params["effort"], "off");
    let messages = params["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    for (message, role) in messages.iter().zip(["system", "user"]) {
        let mut keys: Vec<&str> = message
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["role", "text"]);
        assert_eq!(message["role"], role);
    }
    assert!(
        messages[0]["text"]
            .as_str()
            .unwrap()
            .contains("<persona>\nA cheerful voice.\n</persona>\n")
    );
    assert_eq!(
        messages[1]["text"],
        "<chat-records>\n[r] before 11\n</chat-records>\n<current-messages>\n[c] row 11\n[c] row 12\n</current-messages>\n"
    );
}

/// 指定了模型：只写 `model`，不写 `side`、`session`；`effort` 照带。
#[test]
fn a_chosen_model_replaces_the_side_request() {
    let referee = Referee::load().unwrap();
    let (core, client) = core_answering(YES);
    let call = Call {
        model: Some("@fast"),
        ..CALL
    };
    referee.judge(&client, &call, &weighed(&referee, false));
    let asked = sent(&core, "model.call");
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["model"], "@fast");
    assert_eq!(asked[0]["effort"], "off");
    assert!(asked[0].get("side").is_none());
    assert!(asked[0].get("session").is_none());
}

/// 思考程度照设置原样交（施工 LV-50）：别的档位的名字原样写进 `effort`；没设的（跟随模型的设置）不写这一格。
#[test]
fn the_effort_is_the_setting_and_unset_is_left_out() {
    let referee = Referee::load().unwrap();
    let (core, client) = core_answering(YES);
    let high = Call {
        effort: Some("high"),
        ..CALL
    };
    referee.judge(&client, &high, &weighed(&referee, false));
    let follow = Call {
        effort: None,
        ..CALL
    };
    let outcome = referee.judge(&client, &follow, &weighed(&referee, false));
    assert!(outcome.speak);
    let asked = sent(&core, "model.call");
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0]["effort"], "high");
    assert!(asked[1].get("effort").is_none(), "{}", asked[1]);
    assert_eq!(asked[1]["side"], "judge");
}

/// 核心不认 `effort`（回 `bad_params`）：去掉它再问一次，这一次判成了；下一次直接不带。
#[test]
fn effort_is_dropped_after_bad_params() {
    let referee = Referee::load().unwrap();
    let (core, client) = core_answering(YES);
    core.answer("model.call", |params| match params.get("effort") {
        Some(_) => Err(refused("bad_params")),
        None => Ok(json!({"text": YES, "provider": "p", "model": "m", "usage": {}})),
    });
    let first = referee.judge(&client, &CALL, &weighed(&referee, false));
    assert!(first.speak);
    assert_eq!(first.tries, 1);
    let asked = sent(&core, "model.call");
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0]["effort"], "off");
    assert!(asked[1].get("effort").is_none());

    let second = referee.judge(&client, &CALL, &weighed(&referee, false));
    assert!(second.speak);
    let asked = sent(&core, "model.call");
    assert_eq!(asked.len(), 3);
    assert!(asked[2].get("effort").is_none());
}

/// 去掉 `effort` 以后还是 `bad_params`：毛病不在 `effort`，判不了，下一次照旧带着它问。
#[test]
fn effort_is_kept_when_bad_params_is_about_something_else() {
    let referee = Referee::load().unwrap();
    let (core, client) = core_answering(YES);
    core.answer("model.call", |_| Err(refused("bad_params")));
    let outcome = referee.judge(&client, &CALL, &weighed(&referee, false));
    assert_eq!(
        outcome.judged,
        Err(Unjudged::Refused("bad_params".to_string()))
    );
    referee.judge(&client, &CALL, &weighed(&referee, false));
    let asked = sent(&core, "model.call");
    assert_eq!(asked.len(), 4);
    assert_eq!(asked[2]["effort"], "off");
}

/// 不带人格：没有人格编号的、出厂参数关了的不读；读不到的不带，照样问。
#[test]
fn the_persona_is_left_out_when_there_is_none() {
    let mut referee = Referee::load().unwrap();
    let (core, client) = core_answering(YES);
    let call = Call {
        persona: None,
        ..CALL
    };
    referee.judge(&client, &call, &weighed(&referee, false));
    referee.params.judge.persona = false;
    referee.judge(&client, &CALL, &weighed(&referee, false));
    assert!(sent(&core, "persona.read").is_empty());

    referee.params.judge.persona = true;
    core.answer("persona.read", |_| Err(refused("unknown_persona")));
    let outcome = referee.judge(&client, &CALL, &weighed(&referee, false));
    assert!(outcome.speak);
    assert_eq!(sent(&core, "persona.read").len(), 1);
    for params in sent(&core, "model.call") {
        let system = params["messages"][0]["text"].as_str().unwrap().to_string();
        assert!(!system.contains("<persona>"), "{system}");
    }
}

/// 核心拒了 `model.call`、拒了 `venue.records`：判不了，有点名的照接，没有的不接；拒了记录的不再问判官。
#[test]
fn refusals_are_unjudged() {
    let referee = Referee::load().unwrap();
    let (core, client) = core_answering(YES);
    core.answer("model.call", |_| Err(refused("no_model")));
    let named = referee.judge(&client, &CALL, &weighed(&referee, true));
    assert!(named.speak);
    assert_eq!(named.judged, Err(Unjudged::Refused("no_model".to_string())));
    let plain = referee.judge(&client, &CALL, &weighed(&referee, false));
    assert!(!plain.speak);

    let (core, client) = core_answering(YES);
    core.answer("venue.records", |_| Err(refused("session_not_found")));
    let outcome = referee.judge(&client, &CALL, &weighed(&referee, true));
    assert!(outcome.speak);
    assert_eq!(
        outcome.judged,
        Err(Unjudged::Refused("session_not_found".to_string()))
    );
    assert!(sent(&core, "model.call").is_empty());
}

/// 等不到判官：超时，判不了，有点名的照接。
#[test]
fn a_slow_judge_times_out() {
    let mut referee = Referee::load().unwrap();
    referee.params.judge.attempt_timeout = 100;
    referee.params.judge.timeout = 200;
    let (core, client) = core_answering(YES);
    core.answer("model.call", |_| {
        std::thread::sleep(Duration::from_millis(400));
        Ok(json!({"text": YES}))
    });
    let outcome = referee.judge(&client, &CALL, &weighed(&referee, true));
    assert_eq!(outcome.judged, Err(Unjudged::Timeout));
    assert!(outcome.speak);
    assert_eq!(outcome.tries, 1);
}

/// 读不出：出厂不重问；`retries` 是 1 的再问一次。
#[test]
fn unreadable_answers_are_retried_by_the_parameter() {
    let mut referee = Referee::load().unwrap();
    let (core, client) = core_answering("I think the AI should answer.");
    let outcome = referee.judge(&client, &CALL, &weighed(&referee, false));
    assert_eq!(
        outcome.judged,
        Err(Unjudged::Unreadable(Unreadable::NoObject))
    );
    assert!(!outcome.speak);
    assert_eq!(outcome.tries, 1);
    referee.params.judge.retries = 1;
    let outcome = referee.judge(&client, &CALL, &weighed(&referee, false));
    assert_eq!(outcome.tries, 2);
    assert_eq!(sent(&core, "model.call").len(), 3);
}

/// 路不是 `Judge` 的不问核心：`Record` 不接，`Commit` 接。
#[test]
fn other_routes_are_not_asked() {
    let referee = Referee::load().unwrap();
    let (core, client) = core_answering(YES);
    let mut record = weighed(&referee, false);
    record.route = Route::Record;
    let mut commit = record.clone();
    commit.route = Route::Commit;
    assert!(!referee.judge(&client, &CALL, &record).speak);
    assert!(referee.judge(&client, &CALL, &commit).speak);
    assert!(calls(&core).is_empty());
}
