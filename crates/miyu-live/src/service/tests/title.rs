//! 直播间会话的标题照调用的那个连接的语言挑（施工 LV-40 补）：中文的 `on` 起的标题是「直播间 90001」。

use serde_json::json;

use super::{method, rig};

#[test]
fn the_title_follows_the_callers_language() {
    let rig = rig("svc-title-zh", json!({"live.room": "90001"}), false);
    let on = method(&rig.core, "on", json!({}));
    assert_eq!(on["room"], 90001, "{on}");
    let titled: Vec<_> = crate::testing::calls(&rig.core)
        .into_iter()
        .filter(|(name, _)| name == "session.set_meta")
        .map(|(_, params)| params)
        .collect();
    assert_eq!(titled, [json!({"session": "s1", "title": "直播间 90001"})]);
    method(&rig.core, "off", json!({}));
}
