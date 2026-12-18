//! 沙盒改了马上生效（施工 LV-28 乙）：直播开着时推来的 `live.session.sandbox` 变了，对直播会话调一次 `session.configure`；
//! 改成了 `status` 照新的值说、日志记一条；核心回错的照旧的值说、另加一句原因；值没变的、关着时推来的、别的项都不调核心。

use serde_json::{Value, json};

use super::{Rig, method, rig};

const ON: &str = "沙盒：开着";
const OFF: &str = "沙盒：关着";

fn lines(status: &Value) -> Vec<String> {
    status["text"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

/// `status` 里沙盒的那一句和它后面的一句（没改成的那一句在沙盒那一句的紧后面）。
fn sandbox_lines(status: &Value) -> (String, String) {
    let text = lines(status);
    let at = text
        .iter()
        .position(|line| line.starts_with("沙盒："))
        .unwrap();
    (text[at].clone(), text[at + 1].clone())
}

/// 假核心收到的 `session.configure` 的参数。
fn configured(rig: &Rig) -> Vec<Value> {
    rig.core
        .received()
        .into_iter()
        .filter(|line| line["method"] == "session.configure")
        .map(|line| line["params"].clone())
        .collect()
}

/// 后台日志里 `sandbox` 的那几行。
fn logged(rig: &Rig) -> Vec<Value> {
    std::fs::read_to_string(rig.dir.path().join(crate::eventlog::FILE))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["kind"] == "sandbox")
        .collect()
}

/// 开着的、沙盒照配置开着的直播（施工 LV-41 己以后默认关，这几条从开着起看改动，所以配置里写明开着）。
fn started(name: &str, answer: Result<Value, Value>) -> Rig {
    started_with(
        name,
        answer,
        json!({"live.room": "90001", "live.session.sandbox": true}),
    )
}

fn started_with(name: &str, answer: Result<Value, Value>, config: Value) -> Rig {
    let rig = rig(name, config, false);
    rig.core
        .answer("session.configure", move |_| answer.clone());
    let on = method(&rig.core, "on", json!({}));
    assert_eq!(on["room"], 90001, "{on}");
    rig
}

/// 开着时从真改成假：调一次、参数是直播会话和假；`status` 马上说关着，日志记一条；再改回真，同样再调一次。
#[test]
fn a_change_while_on_configures_the_live_session_at_once() {
    let rig = started("svc-sandbox-on", Ok(json!({})));
    assert!(
        sandbox_lines(&method(&rig.core, "status", json!({})))
            .0
            .starts_with(ON)
    );
    rig.push(&json!({"live.session.sandbox": false}));
    assert_eq!(
        configured(&rig),
        [json!({"session": "s1", "sandbox": false})]
    );
    let status = method(&rig.core, "status", json!({}));
    assert_eq!(status["sandbox"], false, "{status}");
    let (said, next) = sandbox_lines(&status);
    assert!(said.starts_with(OFF), "{said}");
    assert!(!next.starts_with("沙盒没有改成"), "{next}");
    let log = logged(&rig);
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(log[0]["on"], false, "{log:?}");
    assert!(log[0]["at"].as_u64().is_some_and(|at| at > 0), "{log:?}");
    rig.push(&json!({"live.session.sandbox": true}));
    assert_eq!(
        configured(&rig),
        [
            json!({"session": "s1", "sandbox": false}),
            json!({"session": "s1", "sandbox": true})
        ]
    );
    let status = method(&rig.core, "status", json!({}));
    assert_eq!(status["sandbox"], true, "{status}");
    assert!(sandbox_lines(&status).0.starts_with(ON));
    assert_eq!(logged(&rig).len(), 2);
    method(&rig.core, "off", json!({}));
}

/// 核心回错：`status` 照旧的值说，紧接着说没改成和原因码；日志不记；配置的值不动，关了以后照配置说、下一次开播照配置。
/// 之后配置又改回和直播会话一样的值：不调核心，那一句去掉。
#[test]
fn a_refused_change_keeps_the_old_value_and_says_why() {
    let refusal = json!({"code": -32010, "message": "no", "data": {"reason": "needs_approval"}});
    let rig = started("svc-sandbox-refused", Err(refusal));
    rig.push(&json!({"live.session.sandbox": false}));
    assert_eq!(
        configured(&rig),
        [json!({"session": "s1", "sandbox": false})]
    );
    let status = method(&rig.core, "status", json!({}));
    assert_eq!(status["sandbox"], true, "{status}");
    let (said, next) = sandbox_lines(&status);
    assert!(said.starts_with(ON), "{said}");
    assert_eq!(
        next,
        "沙盒没有改成：needs_approval。现在这场直播里沙盒还是开着。"
    );
    assert!(logged(&rig).is_empty());
    rig.push(&json!({"live.session.sandbox": true}));
    assert_eq!(configured(&rig).len(), 1, "the same value calls nothing");
    let (said, next) = sandbox_lines(&method(&rig.core, "status", json!({})));
    assert!(said.starts_with(ON), "{said}");
    assert!(!next.starts_with("沙盒没有改成"), "{next}");

    rig.push(&json!({"live.session.sandbox": false}));
    assert_eq!(configured(&rig).len(), 2);
    method(&rig.core, "off", json!({}));
    let status = method(&rig.core, "status", json!({}));
    assert_eq!(status["sandbox"], false, "the setting is left as it was");
    let (said, next) = sandbox_lines(&status);
    assert!(said.starts_with(OFF), "{said}");
    assert!(!next.starts_with("沙盒没有改成"), "{next}");
    method(&rig.core, "on", json!({}));
    let opened: Vec<Value> = rig
        .core
        .received()
        .into_iter()
        .filter(|line| line["method"] == "venue.session")
        .map(|line| line["params"]["sandbox"].clone())
        .collect();
    assert_eq!(opened, [json!(true), json!(false)]);
    method(&rig.core, "off", json!({}));
}

/// 值没变的（同样的假、变成没有设置也就是默认的假，施工 LV-41 己）、只改了别的项的（含施工 LV-30 拿掉的旧键
/// `live.pace.rest`），开着时都不调核心，`status` 照旧。
#[test]
fn pushes_that_leave_the_sandbox_as_it_is_call_nothing() {
    let rig = started_with(
        "svc-sandbox-same",
        Ok(json!({})),
        json!({"live.room": "90001"}),
    );
    rig.push(&json!({"live.session.sandbox": false}));
    rig.push(&json!({"live.session.sandbox": null}));
    rig.push(&json!({"live.pace.rest": 30, "live.chat.banned": ["样本词"]}));
    assert!(configured(&rig).is_empty());
    let status = method(&rig.core, "status", json!({}));
    assert_eq!(
        (status["sandbox"].clone(), status["reply"].clone()),
        (json!(false), json!({"judge": "model"}))
    );
    assert!(logged(&rig).is_empty());
    method(&rig.core, "off", json!({}));
}

/// 关着时推来（默认的关改成开，施工 LV-41 己以后）：不调核心；`status` 照配置说，下一次开播照配置交给 `venue.session`。
#[test]
fn a_push_while_off_waits_for_the_next_on() {
    let rig = rig("svc-sandbox-off", json!({"live.room": "90001"}), false);
    rig.core.answer("session.configure", |_| Ok(json!({})));
    rig.push(&json!({"live.session.sandbox": true}));
    assert!(configured(&rig).is_empty());
    let status = method(&rig.core, "status", json!({}));
    assert_eq!(status["sandbox"], true);
    method(&rig.core, "on", json!({}));
    assert!(configured(&rig).is_empty());
    let opened = rig
        .core
        .received()
        .into_iter()
        .find(|line| line["method"] == "venue.session")
        .unwrap();
    assert_eq!(opened["params"]["sandbox"], true, "{opened}");
    assert_eq!(method(&rig.core, "status", json!({}))["sandbox"], true);
    method(&rig.core, "off", json!({}));
}
