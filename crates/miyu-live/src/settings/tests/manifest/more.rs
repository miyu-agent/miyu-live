//! 读清单的测试接着 `manifest.rs`：说明在设置页里放得下（施工 LV-35 丙、LV-41 己、LV-44 戊），判官的旁路请求和用途
//! （施工 LV-31），直播会话进会话列表、直播间号的新说明（施工 LV-40）。

use super::{SLIDERS, Table, manifest, quoted};

/// 这几项的中文说明照施工单原文（沙盒的照施工 LV-41 己，对话模型的照施工 LV-65，直播画面的照施工 LV-80）。
const DESCRIPTIONS: [(&str, &str); 10] = [
    (
        "judge.effort",
        "判断用的模型思考多少。档位是所选模型自己的；不思考最快，思考得多的档位判一次可能超过 10 秒的时限，超时的弹幕照判不了处理。",
    ),
    (
        "subtitle.width",
        "字幕文件里每一行最多这么多个汉字的宽度（两个英文字母算一个汉字），超出的另起一行。0 是不断行。",
    ),
    (
        "reply.judge",
        "由模型判断：每条弹幕先问一次轻量模型，扫兴、离谱、恶心的不接。都接：不问，处理到的每一条都接。",
    ),
    (
        "judge.persona",
        "把直播会话的人格也交给判断用的模型，让它照这个人格的脾气决定接不接。",
    ),
    (
        "judge.named",
        "开着时，弹幕里叫了它的名字也先问一次判断用的模型；关掉以后叫了名字的直接接。",
    ),
    (
        "judge.model",
        "不选时照 Miyu 的设置，从轻量模型池取（「判断要不要接弹幕」这个旁路请求）。选了哪个就用哪个；它用不了时，弹幕照判不了处理，不换别的模型。",
    ),
    (
        "reply.budget",
        "每分钟最多处理这么多条弹幕，超出的直接丢掉，AI 看不到。礼物、醒目留言和主播自己发的弹幕不计入。",
    ),
    (
        "session.model",
        "不选择时跟随默认的对话模型，默认的更换之后，下一次回答就使用新的。",
    ),
    (
        "session.sandbox",
        "关着时，直播会话里的每一轮都照会话的权限级别进行，观众的弹幕引起的回答也能使用全部功能。开启后，只有你对着麦克风直接让 AI 做的事可以使用全部功能，别的只能在会话的工作目录里读写文件、执行命令。",
    ),
    (
        "session.screen",
        "AI 每次回答以前先看一眼 OBS 正在推的画面。需要在 OBS 的菜单 工具 → WebSocket 服务器设置 里勾选「开启 WebSocket 服务器」。图片会发给你配置的模型。",
    ),
];

/// 设置页里说明放得下的宽度（一个汉字、假名、全角标点算 2，别的算 1）：滑块那一行显示两行，大约 54 个汉字；别的
/// 大约 98 个汉字（施工 LV-35 丙）。
const SLIDER_WIDTH: usize = 54 * 2;
const ROW_WIDTH: usize = 98 * 2;

/// 一段字在设置页里占的宽度：东亚的宽字（汉字、假名、谚文、全角标点）算 2，别的算 1。
fn width(text: &str) -> usize {
    text.chars()
        .map(|c| {
            let wide = matches!(c as u32,
                0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF
                | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6);
            if wide { 2 } else { 1 }
        })
        .sum()
}

/// 一格三种语言的文字（`{ en = "…", zh = "…", ja = "…" }`）里每一种语言的那一句。
fn languages(value: &str) -> Vec<(&'static str, String)> {
    ["en", "zh", "ja"]
        .into_iter()
        .map(|language| {
            let (_, rest) = value
                .split_once(&format!("{language} = \""))
                .unwrap_or_else(|| panic!("no {language}: {value}"));
            (language, rest.split_once('"').unwrap().0.to_string())
        })
        .collect()
}

/// 说明在设置页里放得下（施工 LV-35 丙）：滑块那一行大约 54 个汉字，别的大约 98 个汉字，接弹幕那四项和它们的选项的
/// 说明三种语言都在这个数以内（别的项不归这一步）；中文说明照施工单原文。
#[test]
fn the_descriptions_fit_the_settings_page() {
    let all = manifest();
    let mut checked = 0;
    for (key, _) in DESCRIPTIONS {
        let table = all
            .iter()
            .find(|table| table.head == format!("settings.{key}"))
            .unwrap();
        let limit = if SLIDERS.iter().any(|(slider, ..)| *slider == key) {
            SLIDER_WIDTH
        } else {
            ROW_WIDTH
        };
        let mut texts = languages(table.get("description").unwrap());
        if let Some(choices) = table.get("choices") {
            for part in choices.split("description = {").skip(1) {
                texts.extend(languages(part.split_once('}').unwrap().0));
            }
        }
        for (language, text) in texts {
            assert!(
                width(&text) <= limit,
                "{key} {language}: {} > {limit}: {text}",
                width(&text)
            );
            checked += 1;
        }
    }
    assert_eq!(
        checked,
        10 * 3 + 2 * 3,
        "ten items, two choices, three languages"
    );
    assert_eq!(width("AI 看不到。"), 3 + 8);
    for (key, description) in DESCRIPTIONS {
        let item = all
            .iter()
            .find(|table| table.head == format!("settings.{key}"))
            .unwrap();
        assert_eq!(item.zh("description"), description, "{key}");
    }
}

/// 判官（施工 LV-31）：旁路请求 `judge` 用轻量档，用途 `judge`，名字三种语言都有，中文照施工单。编号同程序里调
/// `model.call` 时写的。
#[test]
fn the_judge_side_request_and_purpose_are_declared() {
    let all = manifest();
    let sides: Vec<&Table> = all.iter().filter(|table| table.head == "[side]").collect();
    assert_eq!(sides.len(), 1);
    assert_eq!(
        sides[0].get("id"),
        Some(quoted(crate::judge::SIDE).as_str())
    );
    assert_eq!(sides[0].get("tier"), Some("\"lite\""));
    assert_eq!(sides[0].zh("name"), "判断要不要接弹幕");
    // 核心要求旁路请求写 `summary`，缺了整份清单读不成。
    assert_eq!(sides[0].zh("summary"), "直播里判断要不要接最新的几条弹幕");
    let purposes: Vec<&Table> = all
        .iter()
        .filter(|table| table.head == "[purpose]")
        .collect();
    assert_eq!(purposes.len(), 1);
    assert_eq!(
        purposes[0].get("id"),
        Some(quoted(crate::judge::PURPOSE).as_str())
    );
    assert_eq!(purposes[0].zh("name"), "直播的判官");
}

/// 施工 LV-40：`[connection]` 有 `sessions`（直播会话列进本机的会话列表、分在「直播」这一组），三种语言照施工单原文，
/// 平台和 `owner` 照旧；直播间号的说明换成「填了就自动连上、清空就断开」，中文照施工单原文，英文、日文都在。
#[test]
fn live_sessions_are_listed_and_the_room_connects_by_itself() {
    let all = manifest();
    let connection = all.iter().find(|table| table.head == "connection").unwrap();
    assert_eq!(
        connection.get("sessions"),
        Some(r#"{ en = "Live", zh = "直播", ja = "ライブ配信" }"#)
    );
    assert_eq!(connection.get("platform"), Some("\"live\""));
    assert_eq!(connection.get("owner"), Some("\"live:owner\""));
    // 给直播会话起标题（`session.set_meta`）要 `sessions.drive`（施工 LV-40 补）。
    let process = all.iter().find(|table| table.head == "process").unwrap();
    assert_eq!(
        process.get("capabilities"),
        Some(r#"["act_for_external", "packages.call", "tools", "sessions.drive"]"#)
    );
    let room = all
        .iter()
        .find(|table| table.head == "settings.room")
        .unwrap();
    assert_eq!(
        room.zh("description"),
        "直播间的房间号。填了以后，这个包开着时会自动连上这个直播间；清空就断开。"
    );
    let all_languages = room.get("description").unwrap();
    assert!(
        all_languages.contains("by itself") && all_languages.contains("自動で"),
        "{all_languages}"
    );
}

/// 思考程度（施工 LV-50）：核心 PC-5 的 `type = "effort"`，`model` 指同一节里的 `judge.model`（写法同 `shown_when` 指项：
/// 组里的项写 `<组>.<名字>`），出厂 `off`；排在「判断用的模型」后面，同在「由模型判断时」那一节（节上挂着 `shown_when`）。
/// 清单的注释写明要带 PC-5 的核心（最低核心的数施工 LV-61 丙填上了，由 `release.rs` 守着）。
#[test]
fn the_effort_follows_the_judge_model() {
    let all = manifest();
    let effort = all
        .iter()
        .find(|table| table.head == "settings.judge.effort")
        .unwrap();
    assert_eq!(effort.get("type"), Some("\"effort\""));
    assert_eq!(effort.get("model"), Some("\"judge.model\""));
    assert_eq!(effort.get("default"), Some("\"off\""));
    let heads: Vec<&str> = all.iter().map(|table| table.head.as_str()).collect();
    let at = |head: &str| heads.iter().position(|one| *one == head).unwrap();
    assert_eq!(at("settings.judge.effort"), at("settings.judge.model") + 1);
    let section = all
        .iter()
        .find(|table| table.head == "settings.judge")
        .unwrap();
    assert_eq!(
        section.get("shown_when"),
        Some(r#"{ "reply.judge" = "model" }"#)
    );
    let text = std::fs::read_to_string(super::MANIFEST).unwrap();
    assert!(text.contains("要带 PC-5"), "the core version note");
    assert_eq!(quoted("judge.model"), "\"judge.model\"");
}
