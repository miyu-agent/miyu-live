//! 普通弹幕交不交给引擎由直播包这一头判（施工 LV-30 乙，LV-35 甲照旧）：`on` 和重交场景的 `plain_after_ms` 一律是 0，
//! 开完核对 `status` 是 0，旧的引擎（`bad_params`，或者 `status` 的数不是 0）算失败并收回场景；旧的键 `live.pace.rest`
//! 什么值都不认、不让 `on` 拒绝；开着时引擎推来的事件记进 AI 最近说了的几轮，判官的条件照它算（施工 LV-35 丁）。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Map, Value, json};

use super::{FakeRoom, OnError, Refused, Settings, Stage, all, calls, rig, stage, steps, wait_for};
use crate::clock::{Clock, ManualClock};
use crate::eventlog::EventLog;
use crate::pump::tests::chat;
use crate::testdir::TempDir;

fn scenes(core: &miyu_ext::FakeCore) -> Vec<Value> {
    calls(core)
        .into_iter()
        .filter(|(_, params)| params["method"] == "scene" && params["params"]["on"] == true)
        .map(|(_, params)| params["params"]["plain_after_ms"].clone())
        .collect()
}

fn writes(core: &miyu_ext::FakeCore) -> Vec<Value> {
    calls(core)
        .into_iter()
        .filter(|(_, params)| params["method"] == "write")
        .map(|(_, params)| params["params"].clone())
        .collect()
}

/// `on` 交 0，开完查一次 `status`。
#[test]
fn on_hands_zero_over_and_checks_it() {
    let room = FakeRoom::default();
    let (core, client) = rig();
    let stage = stage(&room);
    stage
        .on(&client, Some(1), &Settings::default(), None)
        .unwrap();
    assert_eq!(scenes(&core), [json!(0)]);
    assert_eq!(
        steps(&core)[5..],
        ["bus.call:scene:true", "bus.call:status", "venue.plugins"]
    );
    stage.off(&client);
}

/// 配置里留着旧的键 `live.pace.rest`（好的、0、超出范围的、不是数的）：读出来和默认一样，`on` 照样成，交的还是 0。
#[test]
fn the_old_rest_key_is_not_read() {
    let room = FakeRoom::default();
    for value in [json!(30), json!(0), json!(121), json!("FAKE-VALUE")] {
        let mut config = Map::new();
        config.insert("live.pace.rest".to_string(), value.clone());
        let settings = Settings::from_config(&config);
        assert_eq!(settings, Settings::default(), "{value}");
        let (core, client) = rig();
        let stage = stage(&room);
        stage.on(&client, Some(1), &settings, None).unwrap();
        assert_eq!(scenes(&core), [json!(0)], "{value}");
        stage.off(&client);
    }
}

/// 开着的时候引擎的宿主重启了（`write` 回 `no_scene`）：记行的那一头重交场景，交的也是 0。
#[test]
fn a_rescene_while_on_hands_zero_over_too() {
    let (core, client) = rig();
    let first = Arc::new(AtomicBool::new(true));
    let last = Arc::new(Mutex::new(Value::Null));
    core.answer("bus.call", move |params| match params["method"].as_str() {
        Some("write") if first.swap(false, Ordering::SeqCst) => Err(
            json!({"code": -32010, "message": "x", "data": {"reason": "method_failed", "code": "no_scene"}}),
        ),
        Some("scene") => {
            *last.lock().unwrap() = params["params"]["plain_after_ms"].clone();
            Ok(json!({"plugins": [], "names": []}))
        }
        Some("status") => Ok(json!({"plain_after_ms": last.lock().unwrap().clone()})),
        _ => Ok(json!({})),
    });
    let room = FakeRoom::default();
    let stage = stage(&room);
    stage.on(&client, Some(1), &all(), None).unwrap();
    room.send(chat(1001, "样本观众甲", "你好", false));
    wait_for(|| stage.snapshot().unwrap().tally.written == 1);
    assert_eq!(scenes(&core), [json!(0), json!(0)]);
    assert_eq!(stage.snapshot().unwrap().tally.rescened, 1);
    stage.off(&client);
}

/// 旧的引擎：带着 `plain_after_ms` 回 `bad_params` 算太旧，只调一次、不去掉这一格重试；`status` 没有这个字段、是它
/// 自己的默认 4000、不是整数，也算太旧，交过去的场景收回。都不连直播间。
#[test]
fn an_old_engine_fails_on_and_the_scene_is_taken_back() {
    let room = FakeRoom::default();
    let (core, client) = rig();
    core.answer("bus.call", |_| {
        Err(json!({"code": -32010, "message": "x", "data": {"reason": "method_failed", "code": "bad_params"}}))
    });
    let got = stage(&room).on(&client, Some(1), &Settings::default(), None);
    assert_eq!(got.unwrap_err(), OnError::Refused(Refused::TooOldForRest));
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
        "no retry without plain_after_ms"
    );
    for status in [
        json!({"banned": 0}),
        json!({"plain_after_ms": 4000}),
        json!({"plain_after_ms": "0"}),
    ] {
        let (core, client) = rig();
        core.answer("bus.call", move |params| match params["method"].as_str() {
            Some("status") => Ok(status.clone()),
            _ => Ok(json!({"plugins": [], "names": []})),
        });
        let stage = stage(&room);
        let got = stage.on(&client, Some(1), &Settings::default(), None);
        assert_eq!(got.unwrap_err(), OnError::Refused(Refused::TooOldForRest));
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
        assert!(stage.snapshot().is_none());
    }
    assert!(room.opened.lock().unwrap().is_empty());
}

/// 一路接起来（手拨的时钟）：引擎推来 AI 刚说完一句，之后来的普通弹幕问判官时「刚说过话」成立（后台日志 `decided` 的
/// 条件里看得到），判官说接以后告诉引擎；主播的弹幕不问判官。`off` 以后再推来的事件、再来的弹幕都不再告诉引擎。
#[test]
fn engine_events_feed_the_judge() {
    let (core, client) = rig();
    core.answer("venue.records", |params| {
        Ok(json!({"records": "", "current": format!("[c] row {}", params["msg"])}))
    });
    core.answer("model.call", |_| {
        Ok(json!({"text": r#"{"relevance": 7, "willingness": 7, "social": 7, "timing": 7, "continuity": 7, "should_reply": true}"#}))
    });
    let room = FakeRoom::default();
    let clock = ManualClock::default();
    clock.set(1_000_000);
    let dir = TempDir::new("stage-plain-turns");
    let stage = Stage::new(
        Arc::new(room.clone()),
        Arc::new(EventLog::new(Some(dir.path()))),
        Arc::new(clock.clone()),
    );
    stage
        .on(&client, Some(1), &Settings::default(), None)
        .unwrap();
    let now = clock.unix_ms();
    stage.note_events(&[
        json!({"kind": "round", "round": 1, "state": "started", "at": now - 2_000}),
        json!({"kind": "saying", "round": 1, "id": 1, "text": "样本", "duration_ms": 2_000, "at": now - 2_000}),
        json!({"kind": "said", "round": 1, "id": 1, "outcome": "finished", "at": now}),
        json!({"kind": "round", "round": 1, "state": "ended", "at": now}),
    ]);
    room.send(chat(2001, "样本主播", "欢迎", true));
    wait_for(|| writes(&core).len() == 1);
    assert_eq!(writes(&core)[0]["text"], "欢迎");
    room.send(chat(1001, "样本观众甲", "主播好", false));
    wait_for(|| writes(&core).len() == 2);
    assert_eq!(writes(&core)[1]["text"], "主播好");
    assert_eq!(writes(&core)[1]["kind"], "plain");
    let asked = calls(&core)
        .iter()
        .filter(|(method, _)| method == "model.call")
        .count();
    assert_eq!(asked, 1, "only the viewer's line is judged");
    let log = std::fs::read_to_string(dir.path().join(crate::eventlog::FILE)).unwrap();
    let decided: Vec<Value> = log
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["kind"] == "decided")
        .collect();
    assert_eq!(decided.len(), 1, "{log}");
    let kinds: Vec<&Value> = decided[0]["conditions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| &hit["kind"])
        .collect();
    assert_eq!(kinds, [&json!("after_speaking")], "{}", decided[0]);
    assert_eq!(stage.snapshot().unwrap().watch.replies.judged, 1);
    stage.off(&client);
    stage.note_events(&[json!({"kind": "round", "round": 2, "state": "ended", "at": now})]);
    room.send(chat(1002, "样本观众乙", "关了以后", false));
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(writes(&core).len(), 2);
}
