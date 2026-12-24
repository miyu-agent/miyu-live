//! 清单 `package/live/package.toml` 的设置（施工 LV-27，LV-28 甲拿掉了「每次最多说多久」，LV-30 丙把「回答之间的间隔」
//! 换成「话多话少」，LV-35 丙拿掉了「话多话少」、把「说话的节奏」换成「接弹幕」）：读清单文件本身，核对十项的键、类型、
//! 默认值、中文名字、顺序，四节的名字和 `shown_when`，滑块的 `slider`、`min`、`max`，要不要接的两个选项，说明在设置页里
//! 放得下（三种语言）。期望值照施工单的表写，不照程序里的常量；另外核对清单里的每一项都有代码在读、沙盒的说明不再说
//! 要等下次开播（施工 LV-28 乙）。
//!
//! 判官的旁路请求和用途（施工 LV-31）：`[[side]]`、`[[purpose]]` 各一段，编号、档位、三种语言的名字。
//!
//! 仓库不依赖 TOML 的库，这里只认清单用到的那一小部分写法（`[表头]`、`[[side]]`、`[[purpose]]`、一行一个 `键 = 值`、
//! `#` 开头的注释，以及 `键 = [` 开头、每个元素一行、单独一行 `]` 结束的数组），认不得的行直接让测试失败，不悄悄跳过。

use serde_json::{Map, json};

use crate::settings::{PREFIX, Settings};

const MANIFEST: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../package/live/package.toml"
);

/// 十五项（施工 LV-44 戊加了字幕的宽度，LV-49 乙加了判断用的模型，LV-50 加了思考程度，LV-65 加了对话模型，LV-80 加了让 AI 看
/// 直播画面）：键（前缀后面的）、类型、默认值（清单里原样的写法，不写的是 `None`）、中文名字。施工 LV-35 丙的表把判断时的
/// 两项写成 `reply.persona`、`reply.named`；核心的 `shown_when` 只能挂在节上、不能指向这一节里面的项，所以它们单独一节
/// `judge`（交回里写明了这一处和施工单不一样）。
const ITEMS: [(&str, &str, Option<&str>, &str); 15] = [
    ("room", "text", None, "直播间号"),
    (
        "reply.judge",
        "option",
        Some("\"model\""),
        "要不要接一条弹幕",
    ),
    ("reply.budget", "int", Some("6"), "每分钟处理的弹幕（条）"),
    ("judge.persona", "bool", Some("true"), "判断时带上人格"),
    (
        "judge.named",
        "bool",
        Some("true"),
        "点名叫它的弹幕也先判断",
    ),
    ("judge.model", "model", None, "判断用的模型"),
    ("judge.effort", "effort", Some("\"off\""), "思考程度"),
    (
        "chat.thank_from",
        "number",
        Some("1.0"),
        "单独致谢的礼物金额（元）",
    ),
    ("chat.banned", "list", None, "禁词"),
    ("subtitle.width", "int", Some("20"), "字幕每行最多多少个字"),
    ("session.model", "model", None, "对话模型"),
    ("session.persona", "persona", None, "人格"),
    ("session.preset", "preset", None, "预设"),
    ("session.sandbox", "bool", Some("false"), "沙盒"),
    ("session.screen", "bool", Some("true"), "让 AI 看直播画面"),
];

/// 五节（施工 LV-44 戊加了字幕，在直播会话前面）：组名、中文名字、`shown_when`（清单里原样的写法，不写的是 `None`）。
const SECTIONS: [(&str, &str, Option<&str>); 5] = [
    ("reply", "接弹幕", None),
    (
        "judge",
        "由模型判断时",
        Some("{ \"reply.judge\" = \"model\" }"),
    ),
    ("chat", "礼物和禁词", None),
    ("subtitle", "字幕", None),
    ("session", "直播会话", None),
];

/// 滑块：键、`min`、`max`。
const SLIDERS: [(&str, &str, &str); 2] =
    [("reply.budget", "1", "60"), ("subtitle.width", "0", "40")];

/// 要不要接的两个选项（施工 LV-35 丙）：值、中文名字、中文说明。
const JUDGE: [(&str, &str, &str); 2] = [
    (
        "model",
        "由模型判断",
        "每条弹幕先问一次轻量模型，扫兴、离谱、恶心的不接。",
    ),
    ("all", "都接", "不问，处理到的每一条都接。"),
];

/// 清单里认的一段一条的表：旁路请求和用途的名字（施工 LV-31）。
const ARRAYS: [&str; 2] = ["side", "purpose"];

/// 一张表：表头（去掉方括号；一段一条的表留一层方括号，如 `[side]`）和它下面的 `键 = 值`（值是原样的文字）。
struct Table {
    head: String,
    keys: Vec<(String, String)>,
}

impl Table {
    fn get(&self, key: &str) -> Option<&str> {
        let mut found = self.keys.iter().filter(|(name, _)| name == key);
        let first = found.next().map(|(_, value)| value.as_str());
        assert!(found.next().is_none(), "[{}] has {key} twice", self.head);
        first
    }

    /// 一格三种语言的文字里的中文（`{ en = "…", zh = "…", ja = "…" }`），三种语言都要在。
    fn zh(&self, key: &str) -> String {
        let value = self
            .get(key)
            .unwrap_or_else(|| panic!("[{}] has no {key}", self.head));
        for language in ["en", "zh", "ja"] {
            assert!(
                value.contains(&format!("{language} = \"")),
                "[{}] {key} has no {language}: {value}",
                self.head
            );
        }
        let (_, rest) = value.split_once("zh = \"").unwrap();
        rest.split_once('"').unwrap().0.to_string()
    }
}

fn tables(text: &str) -> Vec<Table> {
    let mut out: Vec<Table> = Vec::new();
    let mut lines = text.lines().map(str::trim);
    while let Some(line) = lines.next() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(key) = line.strip_suffix(" = [") {
            // 一个元素一行的数组：拼回一行 `[元素, 元素]`，元素后面的逗号留着。
            let mut items = Vec::new();
            loop {
                let item = lines
                    .next()
                    .unwrap_or_else(|| panic!("{key}: the array is not closed"));
                if item == "]" {
                    break;
                }
                assert!(item.starts_with('{'), "{key}: not one item a line: {item}");
                items.push(item.trim_end_matches(',').to_string());
            }
            let table = out
                .last_mut()
                .unwrap_or_else(|| panic!("a key before any table: {line}"));
            table
                .keys
                .push((key.to_string(), format!("[{}]", items.join(", "))));
            continue;
        }
        if let Some(head) = line.strip_prefix("[[") {
            // 一段一条的表（施工 LV-31）：表头记成 `[名字]`，可以有几段。
            let head = head.strip_suffix("]]").unwrap();
            assert!(ARRAYS.contains(&head), "unexpected array of tables: {line}");
            out.push(Table {
                head: format!("[{head}]"),
                keys: Vec::new(),
            });
            continue;
        }
        if let Some(head) = line.strip_prefix('[') {
            let head = head.strip_suffix(']').unwrap();
            assert!(out.iter().all(|table| table.head != head), "[{head}] twice");
            out.push(Table {
                head: head.to_string(),
                keys: Vec::new(),
            });
            continue;
        }
        let (key, value) = line
            .split_once(" = ")
            .unwrap_or_else(|| panic!("not `key = value`: {line}"));
        let table = out
            .last_mut()
            .unwrap_or_else(|| panic!("a key before any table: {line}"));
        table
            .keys
            .push((key.trim().to_string(), value.trim().to_string()));
    }
    out
}

fn manifest() -> Vec<Table> {
    tables(&std::fs::read_to_string(MANIFEST).unwrap())
}

fn quoted(text: &str) -> String {
    format!("\"{text}\"")
}

/// 设置的表头照施工单的顺序：直播间号，然后每一节的表在这一节的几项前面；没有别的设置（以前平铺的键、「说话的节奏」
/// 那一节都没有了）。
#[test]
fn the_settings_are_the_fifteen_items_in_five_sections() {
    let all = manifest();
    let package = all.iter().find(|table| table.head == "package").unwrap();
    assert_eq!(package.get("prefix"), Some(quoted(PREFIX).as_str()));
    let heads: Vec<&str> = all
        .iter()
        .filter_map(|table| table.head.strip_prefix("settings."))
        .collect();
    let mut want = vec!["room"];
    for (section, ..) in SECTIONS {
        want.push(section);
        want.extend(
            ITEMS
                .iter()
                .map(|(key, ..)| *key)
                .filter(|key| key.split_once('.').map(|(group, _)| group) == Some(section)),
        );
    }
    assert_eq!(heads, want);
    assert_eq!(heads.len(), 20);
    assert!(
        heads.iter().all(|head| !head.starts_with("pace")),
        "{heads:?}"
    );

    let table = |key: &str| {
        all.iter()
            .find(|table| table.head == format!("settings.{key}"))
            .unwrap()
    };
    for (section, name, shown_when) in SECTIONS {
        let section = table(section);
        assert_eq!(section.zh("name"), name, "[{}]", section.head);
        assert_eq!(section.get("shown_when"), shown_when, "[{}]", section.head);
        let keys = 1 + usize::from(shown_when.is_some());
        assert_eq!(section.keys.len(), keys, "[{}]", section.head);
    }
    for (key, kind, default, name) in ITEMS {
        let item = table(key);
        assert_eq!(item.get("type"), Some(quoted(kind).as_str()), "{key}");
        assert_eq!(item.get("default"), default, "{key}");
        assert_eq!(item.zh("name"), name, "{key}");
        let description = item.zh("description");
        assert!(!description.is_empty(), "{key}");
        let all = item.get("description").unwrap();
        let named = all.match_indices("live.").any(|(at, _)| {
            all[at + "live.".len()..].starts_with(|next: char| next.is_ascii_lowercase())
        });
        assert!(!named, "{key}: a description names a key");
        assert_eq!(item.get("applies"), Some("\"now\""), "{key}");
        assert_eq!(item.get("layers"), Some("[\"system\"]"), "{key}");
        let slider = SLIDERS.iter().find(|(slider, ..)| *slider == key);
        match slider {
            Some((_, min, max)) => {
                assert_eq!(item.get("slider"), Some("true"), "{key}");
                assert_eq!(item.get("min"), Some(*min), "{key}");
                assert_eq!(item.get("max"), Some(*max), "{key}");
            }
            None => assert_eq!(item.get("slider"), None, "{key}"),
        }
    }
    let thank_from = table("chat.thank_from");
    assert_eq!(
        (
            thank_from.get("min"),
            thank_from.get("max"),
            thank_from.get("step")
        ),
        (Some("0"), Some("100000"), Some("0.1"))
    );
    assert_eq!(table("chat.banned").get("element"), Some("\"text\""));
    assert_eq!(table("room").get("max"), Some("20"));
    // 沙盒改了马上生效（施工 LV-28 乙）：说明里不再说要等下次开播，三种语言都是。
    let sandbox = table("session.sandbox").get("description").unwrap();
    for later in ["下次开播", "next time you go live", "次の配信開始"] {
        assert!(!sandbox.contains(later), "{sandbox}");
    }
}

/// 清单里的每一项，配置里单独设一个不是默认的值，读出来的都和默认的不同：键名和代码读的对得上。
#[test]
fn every_item_in_the_manifest_is_read() {
    let samples = [
        ("room", json!("90001")),
        ("reply.judge", json!("all")),
        ("reply.budget", json!(40)),
        ("judge.persona", json!(false)),
        ("judge.named", json!(false)),
        ("judge.model", json!("sample-provider/sample-model")),
        ("judge.effort", json!("high")),
        ("chat.thank_from", json!(2.5)),
        ("chat.banned", json!(["坏词"])),
        ("session.model", json!("sample-provider/sample-model")),
        ("session.persona", json!("p1")),
        ("session.preset", json!("x")),
        ("session.sandbox", json!(true)),
        ("session.screen", json!(false)),
        ("subtitle.width", json!(0)),
    ];
    let items: Vec<String> = manifest()
        .iter()
        .filter(|table| table.get("type").is_some())
        .filter_map(|table| table.head.strip_prefix("settings.").map(str::to_string))
        .collect();
    assert_eq!(items.len(), samples.len(), "{items:?}");
    for key in items {
        let (_, value) = samples
            .iter()
            .find(|(sample, _)| *sample == key)
            .unwrap_or_else(|| panic!("no sample for {key}"));
        let mut config = Map::new();
        config.insert(format!("{PREFIX}.{key}"), value.clone());
        assert_ne!(
            Settings::from_config(&config),
            Settings::default(),
            "{key} is not read"
        );
    }
}

/// 要不要接（施工 LV-35 丙）：`option`，两个选项照施工单的顺序，各有三种语言的名字和说明，中文照施工单原文；拿掉的
/// 「话多话少」「回答之间的间隔」不在清单里。
#[test]
fn the_judge_item_has_two_choices() {
    let all = manifest();
    let judge = all
        .iter()
        .find(|table| table.head == "settings.reply.judge")
        .unwrap();
    let choices = judge.get("choices").unwrap();
    let items: Vec<&str> = choices
        .trim_start_matches("[{ ")
        .trim_end_matches(" }]")
        .split(" }, { ")
        .collect();
    assert_eq!(items.len(), JUDGE.len(), "{choices}");
    for (item, (value, name, description)) in items.iter().zip(JUDGE) {
        assert!(
            item.starts_with(&format!("value = \"{value}\", ")),
            "{item}"
        );
        let (_, names) = item.split_once("name = {").unwrap();
        let (names, rest) = names.split_once('}').unwrap();
        let (_, descriptions) = rest.split_once("description = {").unwrap();
        for (part, zh) in [(names, name), (descriptions, description)] {
            for language in ["en", "ja"] {
                assert!(
                    part.contains(&format!("{language} = \"")),
                    "{value}: {part}"
                );
            }
            assert!(part.contains(&format!("zh = \"{zh}\"")), "{value}: {part}");
        }
    }
    for gone in [
        "settings.pace",
        "settings.pace.talk",
        "settings.pace.rest",
        "settings.pace.budget",
    ] {
        assert!(all.iter().all(|table| table.head != gone), "{gone}");
    }
}

mod more;
mod release;
