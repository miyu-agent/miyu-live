//! 开着时推来每分钟处理的弹幕（施工 LV-41 乙）：`status` 里现在生效的数（JSON 的 `budget` 和那一句）马上换；关着时推来
//! 的下一次开照它。

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{method, rig};

fn said(status: &Value) -> Vec<String> {
    status["text"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

#[test]
fn a_pushed_budget_shows_in_the_status_at_once() {
    let rig = rig(
        "svc-budget",
        json!({"live.room": "90001", "live.reply.budget": 12}),
        false,
    );
    assert_eq!(method(&rig.core, "on", json!({}))["room"], 90001);
    let status = method(&rig.core, "status", json!({}));
    assert_eq!(status["budget"], 12, "{status}");
    assert!(said(&status).contains(&"每分钟处理的弹幕：12 条".to_string()));
    rig.push(&json!({"live.reply.budget": 30}));
    let deadline = Instant::now() + Duration::from_secs(5);
    while method(&rig.core, "status", json!({}))["budget"] != 30 {
        assert!(Instant::now() < deadline, "the budget did not change");
        std::thread::sleep(Duration::from_millis(10));
    }
    let status = method(&rig.core, "status", json!({}));
    assert!(said(&status).contains(&"每分钟处理的弹幕：30 条".to_string()));
    method(&rig.core, "off", json!({}));
    rig.push(&json!({"live.reply.budget": 45}));
    assert!(
        method(&rig.core, "status", json!({}))
            .get("budget")
            .is_none()
    );
    assert_eq!(method(&rig.core, "on", json!({}))["room"], 90001);
    assert_eq!(method(&rig.core, "status", json!({}))["budget"], 45);
    method(&rig.core, "off", json!({}));
}
