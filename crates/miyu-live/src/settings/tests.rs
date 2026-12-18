//! 配置的默认值、类型不对的照默认、筛子的配置；分节以后的键（施工 LV-27）：新的键读得到、旧的平铺的键不认、范围；
//! 拿掉的「每次最多说多久」（施工 LV-28 甲）、「回答之间的间隔」（施工 LV-30）、「话多话少」和挪走的「每分钟给 AI 看的
//! 弹幕」（施工 LV-35）的键不读；接弹幕的规矩的写法（施工 LV-35 丙）。清单文件里的设置和这里读的键对不对得上，见
//! `manifest`。

use live_event::Yuan;
use serde_json::{Map, Value, json};

use super::{Settings, room, rules_changed};
use crate::reply::{Judge, Rules};

fn config(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

#[test]
fn defaults_and_bad_types() {
    assert_eq!(Settings::from_config(&Map::new()), Settings::default());
    let got = Settings::from_config(&config(json!({
        "live.room": " 12345 ", "live.session.persona": "p1", "live.session.preset": "x",
        "live.reply.budget": 40, "live.chat.thank_from": 0.5, "live.chat.banned": ["坏词", " ", 3],
    })));
    assert_eq!(got.room, Some(12_345));
    assert_eq!((got.persona.as_str(), got.preset.as_str()), ("p1", "x"));
    assert_eq!(got.budget, 40);
    assert!((got.thank_from - 0.5).abs() < 1e-9);
    assert_eq!(got.banned, ["坏词"]);
    assert!(!got.sandbox, "the sandbox is off by default (LV-41)");
    let on = Settings::from_config(&config(json!({"live.session.sandbox": true})));
    assert!(on.sandbox);
    let odd = Settings::from_config(&config(json!({"live.session.sandbox": "yes"})));
    assert!(!odd.sandbox, "a wrong type keeps the default");
    let bad = Settings::from_config(&config(json!({
        "live.room": "abc", "live.reply.budget": 0, "live.chat.thank_from": -1,
    })));
    assert_eq!((bad.room, bad.budget), (None, 6));
    assert!((bad.thank_from - 1.0).abs() < 1e-9);
    assert_eq!(
        got.reply,
        Rules {
            judge: Judge::Model,
            persona: true,
            named: true,
            model: None,
            effort: None,
        },
        "the model decides, with the persona, named lines are judged too (LV-49), following the Miyu model"
    );
    assert_eq!(room("0"), None);
    assert_eq!(room("90001"), Some(90001));
}

/// 分节以前平铺的键（施工 LV-27 以前的 `live.rest` 这类）一个都不认：配置里只有旧键时全照默认；旧键的值不对也不会让
/// `on` 拒绝；新旧都有时照新的。
#[test]
fn old_flat_keys_are_not_read() {
    let old = Settings::from_config(&config(json!({
        "live.rest": 30, "live.say_max": 5, "live.budget": 40, "live.thank_from": 0.5,
        "live.banned": ["坏词"], "live.persona": "p1", "live.preset": "x", "live.sandbox": true,
    })));
    assert_eq!(old, Settings::default());
    let bad_old = Settings::from_config(&config(json!({"live.rest": "abc", "live.say_max": 601})));
    assert_eq!(bad_old, Settings::default());
    let both = Settings::from_config(&config(
        json!({"live.judge": "all", "live.reply.judge": "all"}),
    ));
    assert_eq!(both.reply.judge, Judge::All);
}

/// 每分钟处理的弹幕 1～60 由核心照清单查，这里照以前的做法：0 照默认，1 和 60 照用。
#[test]
fn the_budget_range() {
    let read = |key: &str, value: Value| {
        let mut map = Map::new();
        map.insert(key.to_string(), value);
        Settings::from_config(&map)
    };
    for (value, want) in [(json!(1), 1), (json!(60), 60), (json!(0), 6)] {
        assert_eq!(
            read("live.reply.budget", value.clone()).budget,
            want,
            "{value}"
        );
    }
}

/// 拿掉的「每次最多说多久」（施工 LV-28 甲）、「回答之间的间隔」（施工 LV-30）、「话多话少」和挪走的「每分钟给 AI 看的
/// 弹幕」（施工 LV-35）：配置里还留着 `live.pace.say_max`、`live.pace.rest`、`live.pace.talk`、`live.pace.budget` 的，
/// 什么值都不读、不让哪一项变成不对的。
#[test]
fn the_removed_keys_are_not_read() {
    for key in [
        "live.pace.say_max",
        "live.pace.rest",
        "live.pace.talk",
        "live.pace.budget",
    ] {
        for value in [
            json!(5),
            json!(0),
            json!(601),
            json!("chatty"),
            json!("FAKE-VALUE"),
        ] {
            let mut map = Map::new();
            map.insert(key.to_string(), value.clone());
            assert_eq!(
                Settings::from_config(&map),
                Settings::default(),
                "{key} {value}"
            );
        }
    }
}

/// 要不要接（施工 LV-35 丙）：两种写法照读，别的写法、别的类型照默认的由模型判断；两个开关是布尔的照读，别的类型
/// 照默认。
#[test]
fn the_reply_rules() {
    for (value, want) in [
        (json!("model"), Judge::Model),
        (json!("all"), Judge::All),
        (json!("All"), Judge::Model),
        (json!(""), Judge::Model),
        (json!(2), Judge::Model),
        (json!(null), Judge::Model),
    ] {
        let got = Settings::from_config(&config(json!({ "live.reply.judge": value.clone() })));
        assert_eq!(got.reply.judge, want, "{value}");
    }
    let flipped = Settings::from_config(&config(
        json!({"live.judge.persona": false, "live.judge.named": true}),
    ));
    assert_eq!((flipped.reply.persona, flipped.reply.named), (false, true));
    let odd = Settings::from_config(&config(
        json!({"live.judge.persona": "no", "live.judge.named": 1}),
    ));
    assert_eq!(odd.reply, Rules::default());
}

/// 推来改了的键里有接弹幕的三项之一才算规矩改了；每分钟处理的弹幕、别的项、旧的键不算。
#[test]
fn which_pushes_change_the_rules() {
    for key in ["live.reply.judge", "live.judge.persona", "live.judge.named"] {
        assert!(rules_changed(&config(json!({ key: 1 }))), "{key}");
    }
    for key in [
        "live.reply.budget",
        "live.session.sandbox",
        "live.pace.talk",
        "live.reply.persona",
    ] {
        assert!(!rules_changed(&config(json!({ key: 1 }))), "{key}");
    }
}

/// 预算、门槛、禁词、叫法进筛子；其余照筛子的默认。
#[test]
fn sieve_config_takes_the_settings_and_the_names() {
    let settings = Settings {
        budget: 30,
        thank_from: 2.5,
        banned: vec!["坏词".into()],
        ..Settings::default()
    };
    let sieve = settings.sieve(vec!["小助手".into()]);
    let defaults = live_sieve::Config::default();
    assert_eq!(sieve.plain.per_minute, 30);
    assert_eq!(sieve.plain.burst, defaults.plain.burst);
    assert_eq!(sieve.thank_from, Yuan::from_milli(2_500));
    assert_eq!(sieve.banned, ["坏词"]);
    assert_eq!(sieve.names, ["小助手"]);
    assert_eq!(sieve.named, defaults.named);
}

mod manifest;
