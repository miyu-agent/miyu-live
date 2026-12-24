//! 施工 LV-65：开直播、推配置、重新起来的时候怎么给直播会话设对话模型（发什么、不可用时怎么退回在 `model/tests.rs`）。

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Rig, method, rig};
use crate::model::FILE;
use crate::model::tests::{Known, refusal, resolving};

const GONE: &str = "选定的对话模型不可用，已改用默认的对话模型";

/// 找回来的会话 `s1`、状态目录里没有对过模型的记录（装上这一版以前就有的会话）；假核心配着供应商 `a`、`b`。
fn live(name: &str, mut config: Value) -> (Rig, Known) {
    config["live.room"] = "90001".into();
    let rig = rig(name, config, false);
    std::fs::remove_file(rig.dir.path().join(FILE)).unwrap();
    let known: Known = Arc::new(Mutex::new(["a", "b"].map(str::to_string).into()));
    resolving(&rig.core, &known);
    (rig, known)
}

/// 人手动开（`miyu live on --now`）：不看在不在播，马上交场景。
fn on(rig: &Rig) {
    let answer = method(&rig.core, "on", json!({"now": true}));
    assert_eq!(answer["room"], 90001, "{answer}");
}

fn off(rig: &Rig) {
    method(&rig.core, "off", json!({}));
}

/// 假核心收到的 `session.configure` 的参数。
fn set(rig: &Rig) -> Vec<Value> {
    rig.core
        .received()
        .into_iter()
        .filter(|line| line["method"] == "session.configure")
        .map(|line| line["params"].clone())
        .collect()
}

fn count(rig: &Rig, method: &str) -> usize {
    rig.core
        .received()
        .iter()
        .filter(|line| line["method"] == method)
        .count()
}

/// 状态：`model` 那一格，和那一句在不在。
fn told(rig: &Rig) -> (Value, bool) {
    let status = method(&rig.core, "status", json!({}));
    let said = status["text"]
        .as_array()
        .unwrap()
        .iter()
        .any(|line| line == GONE);
    (status["model"].clone(), said)
}

/// 以前就有的直播会话：头一次开的时候改成跟随默认；之后再开、已经开着又 `on` 都不再设。
#[test]
fn an_existing_live_session_starts_following_the_default_once() {
    let (rig, _) = live("svc-model-found", json!({}));
    on(&rig);
    assert_eq!(set(&rig), [json!({"session": "s1", "model": null})]);
    on(&rig);
    off(&rig);
    on(&rig);
    off(&rig);
    assert_eq!(set(&rig).len(), 1);
    assert_eq!(count(&rig, "model.list"), 0);
}

/// 开着的时候改设置：当场设一次，不另开会话、不动别的（参数只有模型）；清掉的回到 `null`；别的设置改了不设。
#[test]
fn a_change_while_on_sets_the_live_session_at_once() {
    let (rig, _) = live("svc-model-push", json!({}));
    on(&rig);
    rig.push(&json!({"live.session.model": "b/large"}));
    rig.push(&json!({"live.reply.budget": 9}));
    rig.push(&json!({"live.session.model": null}));
    assert_eq!(
        set(&rig),
        [
            json!({"session": "s1", "model": null}),
            json!({"session": "s1", "model": "b/large"}),
            json!({"session": "s1", "model": null})
        ]
    );
    assert_eq!(count(&rig, "venue.session"), 1);
    assert_eq!(told(&rig), (Value::Null, false));
    off(&rig);
}

/// 关着的时候改的：当时不调核心，下一次开的时候设一次。
#[test]
fn a_change_while_off_waits_for_the_next_on() {
    let (rig, _) = live("svc-model-off", json!({}));
    on(&rig);
    off(&rig);
    rig.push(&json!({"live.session.model": "b/large"}));
    assert_eq!(set(&rig).len(), 1);
    on(&rig);
    off(&rig);
    on(&rig);
    off(&rig);
    assert_eq!(
        set(&rig)[1..],
        [json!({"session": "s1", "model": "b/large"})]
    );
}

/// 选的那家供应商删了：重开的时候直播先开好（交了场景、连上了）再看，改成跟随默认，状态里有那一句；加回来以后重开设回选的。
#[test]
fn a_deleted_choice_falls_back_and_the_status_says_so() {
    let (rig, known) = live("svc-model-gone", json!({"live.session.model": "b/large"}));
    on(&rig);
    off(&rig);
    assert_eq!(told(&rig), (Value::Null, false));
    known.lock().unwrap().remove("b");
    on(&rig);
    assert_eq!(set(&rig).last().unwrap()["model"], Value::Null);
    assert_eq!(told(&rig), (json!("unavailable"), true));
    let methods: Vec<String> = rig
        .core
        .received()
        .iter()
        .filter_map(|line| line["method"].as_str().map(str::to_string))
        .collect();
    let last = |method: &str| methods.iter().rposition(|one| one == method).unwrap();
    assert!(last("model.list") > last("venue.plugins"), "{methods:?}");
    assert_eq!(rig.room.opened.lock().unwrap().len(), 2);
    off(&rig);
    // 关着的时候没有直播会话可说。
    assert_eq!(told(&rig), (Value::Null, false));
    known.lock().unwrap().insert("b".to_string());
    on(&rig);
    assert_eq!(set(&rig).last().unwrap()["model"], "b/large");
    assert_eq!(told(&rig), (Value::Null, false));
    off(&rig);
}

/// 模型没有设上（不管核心回什么）：直播照开。
#[test]
fn the_live_session_opens_whatever_happens_to_the_model() {
    for reason in ["needs_approval", "unknown_model", "session_not_found"] {
        let (rig, _) = live(
            &format!("svc-model-{reason}"),
            json!({"live.session.model": "b/large"}),
        );
        rig.core
            .answer("session.configure", move |_| Err(refusal(reason)));
        on(&rig);
        let status = method(&rig.core, "status", json!({}));
        assert_eq!(
            (&status["on"], &status["session"]),
            (&json!(true), &json!("s1"))
        );
        off(&rig);
    }
}

/// 改设置的时候才发现直播会话被删了：照现有的路子重开一个，照新的设置设。
#[test]
fn a_change_that_finds_the_session_deleted_reopens_it() {
    let (rig, _) = live("svc-model-deleted", json!({}));
    on(&rig);
    rig.core.answer("venue.session", |_| {
        Ok(json!({"session": "s2", "created": true}))
    });
    rig.core
        .answer("session.note", |_| Ok(json!({"events": [1]})));
    rig.core.answer("session.configure", |params| {
        if params["session"] == "s1" {
            Err(refusal("session_not_found"))
        } else {
            Ok(json!({}))
        }
    });
    rig.push(&json!({"live.session.model": "b/large"}));
    let deadline = Instant::now() + Duration::from_secs(5);
    while method(&rig.core, "status", json!({}))["session"] != "s2" {
        assert!(Instant::now() < deadline, "not reopened");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        set(&rig)[1..],
        [
            json!({"session": "s1", "model": "b/large"}),
            json!({"session": "s2", "model": "b/large"}),
            json!({"session": "s2", "context": 105_000})
        ]
    );
    off(&rig);
}
