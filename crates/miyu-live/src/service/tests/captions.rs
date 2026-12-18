//! 字幕自己断行（施工 LV-44 戊）：照设置 `subtitle.width` 断 AI 的那一句和「听到的」那一句（说话人和正文一起算）；推送改了
//! 以后下一次写起照新的；0 不断。

use std::time::{Duration, Instant};

use serde_json::json;

use super::{Rig, method, rig};
use crate::subtitles::{AI_FILE, HEARD_FILE};

fn read(rig: &Rig, file: &str) -> String {
    std::fs::read_to_string(rig.dir.path().join(file)).unwrap_or_default()
}

/// 等文件变成 `want`，最多 5 秒。
fn wait_for(rig: &Rig, file: &str, want: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while read(rig, file) != want {
        assert!(Instant::now() < deadline, "{file}: {:?}", read(rig, file));
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn subtitles_wrap_by_the_setting_and_follow_a_push() {
    let rig = rig("svc-captions", json!({"live.subtitle.width": 5}), false);
    let saying = |id: u64, text: &str| {
        method(
            &rig.core,
            "stage.event",
            json!({"events": [{"kind": "saying", "round": id, "id": id, "text": text}]}),
        )
    };
    saying(1, "今天我们一起去公园散步吧");
    wait_for(&rig, AI_FILE, "今天我们一\n起去公园散\n步吧");
    method(
        &rig.core,
        "stage.event",
        json!({"events": [{"kind": "heard", "speaker": "主播", "text": "大家好欢迎来到直播间"}]}),
    );
    // 说话人后面的冒号、空格离上限 8 格以内：在它们后面断。
    wait_for(&rig, HEARD_FILE, "主播:\n大家好欢迎\n来到直播间");
    rig.push(&json!({"live.subtitle.width": 0}));
    saying(2, "今天我们一起去公园散步吧");
    wait_for(&rig, AI_FILE, "今天我们一起去公园散步吧");
    rig.push(&json!({"live.subtitle.width": 3}));
    saying(3, "好的 OK 没问题");
    wait_for(&rig, AI_FILE, "好的\nOK\n没问题");
}

/// `status` 多一句字幕网页的路径（施工 LV-46），JSON 里是 `subtitle_page`；原来两个 txt 的路径还在。
#[test]
fn status_names_the_subtitle_page() {
    let rig = rig("svc-page", json!({}), false);
    let status = method(&rig.core, "status", json!({}));
    let page = rig
        .dir
        .path()
        .join("subtitle.html")
        .to_string_lossy()
        .to_string();
    assert_eq!(status["subtitle_page"], page, "{status}");
    assert_eq!(
        std::fs::read_to_string(&page).unwrap_or_default(),
        crate::subtitle_page::PAGE
    );
    // `to_string` 出来的是 JSON 的写法，Windows 的路径里的反斜杠在里面是两个：换回一个再比。
    let text = status["text"].to_string().replace("\\\\", "\\");
    assert!(
        text.contains(&format!("字幕网页（给 OBS 的浏览器来源用）：{page}")),
        "{text}"
    );
    assert!(status["subtitles"]["ai"].is_string() && status["subtitles"]["heard"].is_string());
}
