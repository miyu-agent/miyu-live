use serde_json::json;

use super::reason;

#[test]
fn the_method_own_words_win_over_the_core_generic_line() {
    // 真的核心交回的样子：外面是笼统的一句，方法自己写的在 data.message 里。
    let failed = json!({"code": -32000, "message": "方法执行失败。",
        "data": {"reason": "method_failed", "code": "no_engine", "message": "对话引擎的包没有装或者没有就绪。"}});
    assert_eq!(reason(&failed), "对话引擎的包没有装或者没有就绪。");
}

#[test]
fn without_inner_words_the_outer_line_is_shown() {
    let plain =
        json!({"code": -32010, "message": "只给人调用。", "data": {"reason": "local_only"}});
    assert_eq!(reason(&plain), "只给人调用。");
    let empty = json!({"message": "外面的一句。", "data": {"message": ""}});
    assert_eq!(reason(&empty), "外面的一句。");
    assert_eq!(reason(&json!({})), "");
}
