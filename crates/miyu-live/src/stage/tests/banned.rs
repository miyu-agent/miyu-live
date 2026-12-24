//! 禁词交给对话引擎（施工 LV-15）：`on` 带、空的不带、超上限不截断就拒绝、旧的引擎（`bad_params` 或者 `status` 对不上）
//! 算失败并收回场景，不去掉词表重试。

use serde_json::json;

use super::{FakeRoom, OnError, Refused, Settings, calls, rig, stage, steps};
use crate::scene::{BANNED_MAX, BANNED_WORD_MAX, TooMuch};

fn with(words: &[&str]) -> Settings {
    Settings {
        banned: words.iter().map(ToString::to_string).collect(),
        ..Settings::default()
    }
}

/// 带着词表开场景，开完查一次 `status` 的个数；空的词表不带这一格（`status` 照样查，那是查 `plain_after_ms` 的，
/// 施工 LV-18、LV-30）。
#[test]
fn on_hands_the_banned_words_over_and_checks_the_count() {
    let (core, client) = rig();
    let room = FakeRoom::default();
    let stage = stage(&room);
    stage
        .on(&client, Some(1), &with(&["样本禁词甲", "样本禁词乙"]), None)
        .unwrap();
    assert_eq!(
        steps(&core),
        [
            "venue.session",
            "session.note",
            "session.configure",
            "session.configure",
            "session.set_meta",
            "bus.call:scene:true",
            "bus.call:status",
            "venue.plugins"
        ]
    );
    let scene = calls(&core)[5].1.clone();
    assert_eq!(
        scene["params"]["banned"],
        json!(["样本禁词甲", "样本禁词乙"])
    );
    stage.off(&client);
    let (core, client) = rig();
    let stage = super::stage(&room);
    stage.on(&client, Some(1), &with(&[]), None).unwrap();
    let scene = calls(&core)[5].1.clone();
    assert!(scene["params"].get("banned").is_none(), "{scene}");
    stage.off(&client);
}

/// 超了上限在 `on` 的时候就拒绝，一个调用都不做（不截断了悄悄交过去）；说的是哪一条超了，不带词本身。
#[test]
fn too_many_or_too_long_words_are_refused_before_anything() {
    let room = FakeRoom::default();
    let many: Vec<String> = (0..=BANNED_MAX).map(|n| format!("词{n}")).collect();
    let (core, client) = rig();
    let settings = Settings {
        banned: many,
        ..Settings::default()
    };
    let got = stage(&room).on(&client, Some(1), &settings, None);
    assert_eq!(
        got.unwrap_err(),
        OnError::Banned(TooMuch::Words(BANNED_MAX + 1))
    );
    assert!(steps(&core).is_empty());
    let long = "长".repeat(BANNED_WORD_MAX + 1);
    let exact = "短".repeat(BANNED_WORD_MAX);
    let (core, client) = rig();
    let got = stage(&room).on(&client, Some(1), &with(&[&exact, &long]), None);
    assert_eq!(got.unwrap_err(), OnError::Banned(TooMuch::Long(2)));
    assert!(steps(&core).is_empty());
    let (_core, client) = rig();
    let ok = stage(&room).on(&client, Some(1), &with(&[&exact]), None);
    assert!(ok.is_ok(), "{ok:?}");
}

/// 旧的引擎：带着词表回 `bad_params` 算太旧，场景没交过去、不重试；悄悄忽略了（`status` 没有 `banned`，或者个数不对）
/// 也算太旧，交过去的场景收回。
#[test]
fn an_old_engine_fails_on_and_is_not_retried_without_the_words() {
    let room = FakeRoom::default();
    let (core, client) = rig();
    core.answer("bus.call", |_| {
        Err(json!({"code": -32010, "message": "x", "data": {"reason": "method_failed", "code": "bad_params"}}))
    });
    let got = stage(&room).on(&client, Some(1), &with(&["样本禁词"]), None);
    assert_eq!(got.unwrap_err(), OnError::Refused(Refused::TooOldForBanned));
    assert_eq!(
        steps(&core),
        [
            "venue.session",
            "session.note",
            "session.configure",
            "session.configure",
            "session.set_meta",
            "bus.call:scene:true"
        ],
        "no retry without the words"
    );
    for status in [json!({"scene": "live:1"}), json!({"banned": 0})] {
        let (core, client) = rig();
        core.answer("bus.call", move |params| match params["method"].as_str() {
            Some("status") => Ok(status.clone()),
            _ => Ok(json!({"plugins": [], "names": []})),
        });
        let got = stage(&room).on(&client, Some(1), &with(&["样本禁词"]), None);
        assert_eq!(got.unwrap_err(), OnError::Refused(Refused::TooOldForBanned));
        assert_eq!(
            steps(&core),
            [
                "venue.session",
                "session.note",
                "session.configure",
                "session.configure",
                "session.set_meta",
                "bus.call:scene:true",
                "bus.call:status",
                "bus.call:scene:false"
            ]
        );
    }
    // 没有词表时的 `bad_params` 算不认 `plain_after_ms` 的那一种太旧（`plain_after_ms` 总是带，施工 LV-18、LV-30）。
    let (core, client) = rig();
    core.answer("bus.call", |_| {
        Err(json!({"code": -32010, "message": "x", "data": {"reason": "method_failed", "code": "bad_params"}}))
    });
    let got = stage(&room).on(&client, Some(1), &with(&[]), None);
    assert_eq!(got.unwrap_err(), OnError::Refused(Refused::TooOldForRest));
}

/// 带了禁词的「没念」（`withheld`）只记进开着的这一次的流量。
#[test]
fn withheld_sentences_count_while_on() {
    let (_core, client) = rig();
    let room = FakeRoom::default();
    let stage = stage(&room);
    stage.note_withheld(5);
    stage
        .on(&client, Some(1), &with(&["样本禁词"]), None)
        .unwrap();
    stage.note_withheld(1);
    stage.note_withheld(2);
    assert_eq!(stage.snapshot().unwrap().watch.withheld, 3);
    stage.off(&client);
}

/// 引擎推来的 `dropped`（施工 LV-71）：`why` 是 `late` 的单独数，只记进开着的这一次的流量；别的原因的不数，也不算进
/// 「没念」、等判断太久、引擎排满。
#[test]
fn lines_dropped_late_count_apart_while_on() {
    let (_core, client) = rig();
    let room = FakeRoom::default();
    let stage = stage(&room);
    let late = |seq: u64| json!({"kind": "dropped", "seq": seq, "why": "late", "at": 5});
    stage.note_events(&[late(9)]);
    stage.on(&client, Some(1), &with(&[]), None).unwrap();
    stage.note_events(&[
        late(10),
        json!({"kind": "dropped", "seq": 11, "why": "silent", "at": 5}),
        json!({"kind": "dropped", "seq": 12, "why": "preempted", "at": 5}),
        json!({"kind": "withheld", "round": 1, "id": 2, "at": 5}),
    ]);
    stage.note_events(&[late(13)]);
    let watch = stage.snapshot().unwrap().watch;
    assert_eq!(watch.engine_late, 2);
    assert_eq!(watch.withheld, 1);
    assert_eq!(watch.replies, crate::traffic::Replies::default());
    stage.off(&client);
}

/// 开着的时候引擎的宿主重启了（`write` 回 `no_scene`）：记行的那一头重交场景，带的是 `on` 时的那一份禁词。
#[test]
fn a_rescene_while_on_carries_the_words_from_on() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let (core, client) = rig();
    let first = Arc::new(AtomicBool::new(true));
    core.answer("bus.call", move |params| match params["method"].as_str() {
        Some("write") if first.swap(false, Ordering::SeqCst) => Err(
            json!({"code": -32010, "message": "x", "data": {"reason": "method_failed", "code": "no_scene"}}),
        ),
        Some("status") => Ok(json!({"banned": 1, "plain_after_ms": 0})),
        _ => Ok(json!({"plugins": [], "names": []})),
    });
    let room = FakeRoom::default();
    let stage = stage(&room);
    let settings = Settings {
        reply: super::all().reply,
        ..with(&["样本禁词"])
    };
    stage.on(&client, Some(1), &settings, None).unwrap();
    room.send(crate::pump::tests::chat(1001, "样本观众甲", "你好", false));
    super::wait_for(|| {
        calls(&core)
            .iter()
            .filter(|(_, params)| params["method"] == "scene")
            .count()
            == 2
    });
    let scenes: Vec<serde_json::Value> = calls(&core)
        .into_iter()
        .filter(|(_, params)| params["method"] == "scene")
        .map(|(_, params)| params["params"]["banned"].clone())
        .collect();
    assert_eq!(scenes, [json!(["样本禁词"]), json!(["样本禁词"])]);
    stage.off(&client);
}
