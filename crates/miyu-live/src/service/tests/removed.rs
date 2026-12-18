//! 拿掉了「每次最多说多久」（施工 LV-28 甲）：`on` 交出去的场景里没有 `speak_max_ms`；引擎的 `status` 没有这一格照样开；
//! 配置里还留着 `live.pace.say_max` 的（什么值都一样）照样开；`status` 的字和 JSON 里都没有它和「说满停下」；
//! 引擎万一推来 `capped`，照不认识的事件处理（原样记进日志，不数、不报错、字幕不动）。

use serde_json::{Value, json};

use super::{method, rig};

fn text(status: &Value) -> String {
    status["text"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join("\n")
}

/// `status` 里没有拿掉的那一项：字里没有那两句的说法，JSON 里没有那两格。
fn assert_gone(status: &Value) {
    let said = text(status);
    for gone in ["每次最多说", "说满停下", "一轮最多说"] {
        assert!(!said.contains(gone), "{gone}: {said}");
    }
    assert!(status.get("say_max").is_none(), "{status}");
    assert!(status["traffic"].get("capped").is_none(), "{status}");
}

/// 配置里留着 `live.pace.say_max`（好的、0、超出范围的、不是数的）：`on` 照样成，场景里没有 `speak_max_ms`；
/// 假引擎的 `status` 没有 `speak_max_ms`（`testing::plain_engine`），也不算太旧。开着、关着的 `status` 都没有它。
#[test]
fn on_hands_over_no_turn_limit_whatever_the_old_key_says() {
    for (n, value) in [json!(5), json!(0), json!(601), json!("FAKE-VALUE")]
        .into_iter()
        .enumerate()
    {
        let rig = rig(
            &format!("svc-say-max-gone-{n}"),
            json!({"live.room": "90001", "live.pace.say_max": value}),
            false,
        );
        assert_gone(&method(&rig.core, "status", json!({})));
        let on = method(&rig.core, "on", json!({"now": true}));
        assert_eq!(on["room"], 90001, "{value}: {on}");
        let scene = rig
            .core
            .received()
            .into_iter()
            .find(|line| line["params"]["method"] == "scene")
            .unwrap();
        let handed = &scene["params"]["params"];
        assert!(handed.get("speak_max_ms").is_none(), "{handed}");
        assert_eq!(handed["plain_after_ms"], 0, "{handed}");
        let status = method(&rig.core, "status", json!({}));
        assert_eq!(status["on"], true, "{status}");
        assert_gone(&status);
        assert!(!status.to_string().contains("FAKE-VALUE"));
        method(&rig.core, "off", json!({}));
    }
}

/// 引擎推来 `capped`：和一个不认识的事件一样，收下就回，原样记进日志，流量不变、不多一格，字幕不动。
#[test]
fn a_capped_event_is_handled_like_any_unknown_event() {
    let rig = rig("svc-capped-unknown", json!({"live.room": "90001"}), false);
    let on = method(&rig.core, "on", json!({"now": true}));
    assert_eq!(on["room"], 90001, "{on}");
    let before = method(&rig.core, "status", json!({}))["traffic"].clone();
    let capped = json!({"kind": "capped", "round": 4, "spoken_ms": 16_500, "dropped": 2, "at": 7});
    let unknown = json!({"kind": "something_new", "round": 5, "at": 8});
    for event in [&capped, &unknown] {
        let got = method(&rig.core, "stage.event", json!({ "events": [event] }));
        assert_eq!(got, json!({}), "{event}");
    }
    let status = method(&rig.core, "status", json!({}));
    assert_eq!(status["traffic"], before, "{status}");
    assert_gone(&status);
    let log_path = rig.dir.path().join(crate::eventlog::FILE);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let logged = loop {
        let written = std::fs::read_to_string(&log_path).unwrap_or_default();
        let staged: Vec<Value> = written
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|line| line["kind"] == "stage")
            .collect();
        if staged.len() == 2 {
            break staged;
        }
        assert!(std::time::Instant::now() < deadline, "{written}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!(logged[0]["event"], capped, "{logged:?}");
    assert_eq!(logged[1]["event"], unknown, "{logged:?}");
    let ai = std::fs::read_to_string(rig.dir.path().join(crate::subtitles::AI_FILE)).unwrap();
    assert_eq!(ai, "", "subtitles are not touched");
    method(&rig.core, "off", json!({}));
}
