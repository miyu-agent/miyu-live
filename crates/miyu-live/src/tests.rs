//! 命令行（`main.rs`）：`miyu live on` 后面的词（施工 LV-64 复核）。

use serde_json::json;

use super::on_params;

/// 房间号、`--now` 先后不论；没有词的是空的；两个房间号、两个 `--now`、别的横杠开头的不认。
#[test]
fn on_takes_a_room_and_now_in_any_order() {
    assert_eq!(on_params(&[]), Some(json!({})));
    assert_eq!(on_params(&["90001"]), Some(json!({"room": "90001"})));
    assert_eq!(on_params(&["--now"]), Some(json!({"now": true})));
    for words in [["90001", "--now"], ["--now", "90001"]] {
        assert_eq!(
            on_params(&words),
            Some(json!({"room": "90001", "now": true}))
        );
    }
    for words in [
        &["1", "2"][..],
        &["--now", "--now"],
        &["--force"],
        &["1", "--now", "2"],
    ] {
        assert_eq!(on_params(words), None, "{words:?}");
    }
}
