//! 主线被清空以后补记直播的说明（施工 LV-52）：对话引擎推来 `{"kind": "cleared", "session"}`，是现在开着的直播会话的，
//! 调一次 `session.note`（原文是 `INTRO`）；会话编号对不上的、直播关着的不调；被拒的记日志，后面的弹幕照常。
//!
//! 说明带 `keep`（施工 LV-56，核心 KF-1）：核心收了的，清空以后核心自己补，这里不再记；旧核心对带 `keep` 的回 `bad_params`，
//! 去掉重记，清空以后照旧自己补。

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Rig, method, rig};
use crate::pump::tests::chat;
use crate::words::INTRO;

fn notes(rig: &Rig) -> Vec<Value> {
    rig.core
        .received()
        .into_iter()
        .filter(|line| line["method"] == "session.note")
        .map(|line| line["params"].clone())
        .collect()
}

fn cleared(rig: &Rig, session: &str) {
    let got = method(
        &rig.core,
        "stage.event",
        json!({"events": [{"kind": "cleared", "session": session}]}),
    );
    assert_eq!(got, json!({}));
}

#[test]
fn a_cleared_live_session_gets_the_intro_again() {
    let rig = rig(
        "svc-cleared",
        json!({"live.room": "90001", "live.reply.judge": "all"}),
        false,
    );
    rig.core
        .answer("session.note", |_| Ok(json!({"events": [1]})));
    assert_eq!(
        method(&rig.core, "on", json!({"now": true}))["session"],
        "s1"
    );
    assert!(
        notes(&rig).is_empty(),
        "the found session already has this intro"
    );
    cleared(&rig, "s9");
    assert!(notes(&rig).is_empty(), "another session");
    cleared(&rig, "s1");
    assert_eq!(
        notes(&rig),
        [json!({"session": "s1", "facts": [{"kind": "live", "text": INTRO, "keep": true}]})]
    );
    assert!(crate::intro::kept(Some(rig.dir.path()), "s1"));
    cleared(&rig, "s1");
    assert_eq!(notes(&rig).len(), 1, "the core keeps it now");
    method(&rig.core, "off", json!({}));
    cleared(&rig, "s1");
    assert_eq!(notes(&rig).len(), 1, "live is off");
}

#[test]
fn a_refused_note_does_not_stop_the_chat() {
    let rig = rig(
        "svc-cleared-refused",
        json!({"live.room": "90001", "live.reply.judge": "all"}),
        false,
    );
    rig.core.answer("session.note", |_| {
        Err(json!({"code": -32010, "message": "no", "data": {"reason": "denied"}}))
    });
    rig.core
        .answer("session.send", |_| Ok(json!({"events": [10]})));
    assert_eq!(
        method(&rig.core, "on", json!({"now": true}))["session"],
        "s1"
    );
    cleared(&rig, "s1");
    assert_eq!(notes(&rig).len(), 1, "tried once, not again");
    rig.room.send(chat(1001, "样本观众甲", "主播好", false));
    let deadline = Instant::now() + Duration::from_secs(5);
    let written = || {
        rig.core
            .received()
            .iter()
            .any(|line| line["method"] == "bus.call" && line["params"]["method"] == "write")
    };
    while !written() {
        assert!(Instant::now() < deadline, "the chat was not written");
        std::thread::sleep(Duration::from_millis(5));
    }
    let log = std::fs::read_to_string(rig.dir.path().join(crate::eventlog::FILE)).unwrap();
    assert!(log.contains("\"denied\""), "{log}");
    assert_eq!(notes(&rig).len(), 1);
    method(&rig.core, "off", json!({}));
}

/// 认 `keep` 的核心：新造的会话记了一次说明、带 `keep`；之后清空了不再记（核心补）。
#[test]
fn a_kept_intro_is_not_noted_again_after_a_clear() {
    let rig = rig(
        "svc-cleared-kept",
        json!({"live.room": "90002", "live.reply.judge": "all"}),
        false,
    );
    rig.core.answer("venue.session", |_| {
        Ok(json!({"session": "s2", "created": true}))
    });
    rig.core
        .answer("session.note", |_| Ok(json!({"events": [1]})));
    assert_eq!(
        method(&rig.core, "on", json!({"now": true}))["session"],
        "s2"
    );
    assert_eq!(
        notes(&rig),
        [json!({"session": "s2", "facts": [{"kind": "live", "text": INTRO, "keep": true}]})]
    );
    cleared(&rig, "s2");
    cleared(&rig, "s2");
    assert_eq!(notes(&rig).len(), 1);
    method(&rig.core, "off", json!({}));
}

/// 以前带着 `keep` 记过、包重新起来以后找回的会话（施工 LV-74）：压缩、清空了核心补，这里一次都不记。
#[test]
fn an_intro_kept_by_an_earlier_run_is_not_noted_again() {
    let rig = rig(
        "svc-cleared-kept-before",
        json!({"live.room": "90001", "live.reply.judge": "all"}),
        false,
    );
    crate::intro::record(Some(rig.dir.path()), "s1", true);
    rig.core
        .answer("session.note", |_| Ok(json!({"events": [1]})));
    assert_eq!(
        method(&rig.core, "on", json!({"now": true}))["session"],
        "s1"
    );
    cleared(&rig, "s1");
    cleared(&rig, "s1");
    assert!(notes(&rig).is_empty(), "the core puts it back by itself");
    method(&rig.core, "off", json!({}));
}

/// 旧核心对带 `keep` 的回 `bad_params`：去掉 `keep` 重记了一次；之后清空了照旧自己补（不带 `keep`）。
#[test]
fn an_old_core_gets_the_intro_again_after_each_clear() {
    let rig = rig(
        "svc-cleared-old",
        json!({"live.room": "90002", "live.reply.judge": "all"}),
        false,
    );
    rig.core.answer("venue.session", |_| {
        Ok(json!({"session": "s2", "created": true}))
    });
    rig.core.answer("session.note", |params| {
        if params["facts"][0].get("keep").is_some() {
            return Err(json!({"code": -32602, "message": "unknown field `keep`",
                              "data": {"reason": "bad_params"}}));
        }
        Ok(json!({"events": [1]}))
    });
    assert_eq!(
        method(&rig.core, "on", json!({"now": true}))["session"],
        "s2"
    );
    let plain = json!({"session": "s2", "facts": [{"kind": "live", "text": INTRO}]});
    let sent = notes(&rig);
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0]["facts"][0]["keep"], true);
    assert_eq!(sent[1], plain);
    cleared(&rig, "s2");
    cleared(&rig, "s2");
    assert_eq!(notes(&rig)[2..], [plain.clone(), plain]);
    method(&rig.core, "off", json!({}));
}
