//! 判断用的模型（施工 LV-49 乙）：没选的照 Miyu 的设置走旁路请求（`side`、`session`），`status` 说「跟随 Miyu 的设置」；推送选了
//! 一个模型，下一条弹幕照核心的规矩只交 `model`（不交 `side`、`session`）；那个模型用不了（核心回
//! `unknown_model`）的这一条判不了、后台日志记一条 `judge_model`、`status` 写明，不退回别的模型。
//!
//! 思考程度（施工 LV-50）：配置里的 `judge.effort` 原样交给 `effort`，推送换了的对之后的判断生效，`status` 跟在模型后面说；
//! 没有值的（跟随模型的设置）不交，`status` 说「跟随模型的设置」。

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{method, rig};
use crate::pump::tests::chat;

const YES: &str = r#"{"relevance": 7, "willingness": 7, "social": 7, "timing": 7, "continuity": 7, "should_reply": true}"#;
const CHOSEN: &str = "sample-provider/sample-judge";

fn lines(status: &Value) -> Vec<String> {
    status["text"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

fn wait_for(label: &str, what: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !what() {
        assert!(Instant::now() < deadline, "waited 5 s for {label}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_judge_model_follows_the_setting() {
    let rig = rig(
        "svc-judge-model",
        json!({"live.room": "90001", "live.judge.effort": "off"}),
        false,
    );
    let seq = std::sync::atomic::AtomicU64::new(10);
    rig.core.answer("session.send", move |_| {
        Ok(json!({"events": [seq.fetch_add(1, std::sync::atomic::Ordering::SeqCst)]}))
    });
    rig.core.answer("venue.records", |params| {
        Ok(json!({"records": "", "current": format!("[c] row {}", params["msg"])}))
    });
    rig.core.answer("persona.read", |_| Ok(json!({"text": ""})));
    rig.core.answer("model.call", |params| {
        if params["model"] == CHOSEN {
            return Err(json!({"code": -32010, "message": "no such model",
                              "data": {"reason": "unknown_model"}}));
        }
        Ok(json!({"text": YES, "provider": "p", "model": "m"}))
    });
    let asked = || -> Vec<Value> {
        rig.core
            .received()
            .into_iter()
            .filter(|line| line["method"] == "model.call")
            .map(|line| line["params"].clone())
            .collect()
    };
    assert_eq!(method(&rig.core, "on", json!({"now": true}))["room"], 90001);
    let status = method(&rig.core, "status", json!({}));
    assert!(
        lines(&status).contains(&"判断用的模型：跟随 Miyu 的设置；思考程度：off".to_string()),
        "{status}"
    );
    assert!(status["reply"].get("model").is_none(), "{status}");
    assert_eq!(status["reply"]["effort"], "off");

    rig.room.send(chat(1001, "样本观众甲", "第一条", false));
    wait_for("the first judge", || asked().len() == 1);
    let first = &asked()[0];
    assert_eq!(
        (&first["side"], &first["session"]),
        (&json!("judge"), &json!("s1"))
    );
    assert!(first.get("model").is_none(), "{first}");
    assert_eq!(first["effort"], "off");

    rig.push(&json!({"live.judge.model": CHOSEN, "live.judge.effort": "high"}));
    rig.room.send(chat(1002, "样本观众乙", "第二条", false));
    wait_for("the second judge", || asked().len() == 2);
    let second = &asked()[1];
    assert_eq!(second["model"], CHOSEN);
    assert!(
        second.get("side").is_none() && second.get("session").is_none(),
        "{second}"
    );
    assert_eq!(second["effort"], "high");
    wait_for("the unavailable model", || {
        method(&rig.core, "status", json!({}))["reply"]["model_unavailable"] == "unknown_model"
    });
    let status = method(&rig.core, "status", json!({}));
    assert_eq!(status["reply"]["model"], CHOSEN);
    let text = lines(&status);
    assert!(
        text.contains(&format!("判断用的模型：{CHOSEN}；思考程度：high")),
        "{text:?}"
    );
    assert!(
        text.contains(&format!(
            "判断用的模型 {CHOSEN} 用不了（unknown_model），这时的弹幕照判不了处理；请在设置里另选一个"
        )),
        "{text:?}"
    );
    assert_eq!(asked().len(), 2, "no fallback to another model");
    let log = std::fs::read_to_string(rig.dir.path().join(crate::eventlog::FILE)).unwrap();
    let noted: Vec<Value> = log
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["kind"] == "judge_model")
        .collect();
    assert_eq!(noted.len(), 1, "{log}");
    assert_eq!(
        (&noted[0]["model"], &noted[0]["code"]),
        (&json!(CHOSEN), &json!("unknown_model"))
    );
    method(&rig.core, "off", json!({}));
}

/// 配置里没有思考程度（跟随模型的设置）：`model.call` 不带 `effort`，`status` 说「跟随模型的设置」、JSON 里没有 `effort`。
#[test]
fn an_unset_effort_is_left_out() {
    let rig = rig(
        "svc-judge-effort-unset",
        json!({"live.room": "90001"}),
        false,
    );
    rig.core
        .answer("session.send", |_| Ok(json!({"events": [10]})));
    rig.core.answer("venue.records", |_| {
        Ok(json!({"records": "", "current": "[c] row"}))
    });
    rig.core.answer("persona.read", |_| Ok(json!({"text": ""})));
    rig.core.answer("model.call", |_| {
        Ok(json!({"text": YES, "provider": "p", "model": "m"}))
    });
    assert_eq!(method(&rig.core, "on", json!({"now": true}))["room"], 90001);
    let status = method(&rig.core, "status", json!({}));
    assert!(
        lines(&status)
            .contains(&"判断用的模型：跟随 Miyu 的设置；思考程度：跟随模型的设置".to_string()),
        "{status}"
    );
    assert!(status["reply"].get("effort").is_none(), "{status}");
    rig.room.send(chat(1001, "样本观众甲", "第一条", false));
    let asked = || -> Vec<Value> {
        rig.core
            .received()
            .into_iter()
            .filter(|line| line["method"] == "model.call")
            .map(|line| line["params"].clone())
            .collect()
    };
    wait_for("the judge", || asked().len() == 1);
    assert!(asked()[0].get("effort").is_none(), "{}", asked()[0]);
    method(&rig.core, "off", json!({}));
}
