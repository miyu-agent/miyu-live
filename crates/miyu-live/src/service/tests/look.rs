//! 总线上的 `stage.look`（施工 LV-80）：交场景时说能给画面；只给正交着场景的那个会话；设置里关着的不给、交场景也不说；开着时
//! 打开它重交一次场景；引擎推来的事件管上一张还算不算数；`status` 的那一句。

use std::time::{Duration, Instant};

use live_obs::{Access, Found};
use serde_json::{Value, json};

use super::{Rig, method, rig};
use crate::screen::tests::{FakeObs, PASSWORD};

/// 开着、场景交着，对着一个假的 OBS。
fn live(name: &str, mut config: Value) -> (Rig, FakeObs) {
    config["live.room"] = "90001".into();
    let rig = rig(name, config, false);
    let seq = std::sync::atomic::AtomicU64::new(10);
    rig.core.answer("session.send", move |_| {
        Ok(json!({"events": [seq.fetch_add(1, std::sync::atomic::Ordering::SeqCst)]}))
    });
    rig.core.answer("blob.put", |_| {
        Ok(json!({"blob": "sha256:00", "name": "stream.jpg", "media_type": "image/jpeg"}))
    });
    let obs = FakeObs::new();
    obs.show(&rig.service.screen);
    assert_eq!(
        method(&rig.core, "on", json!({"now": true}))["session"],
        "s1"
    );
    (rig, obs)
}

fn look(rig: &Rig, params: Value) -> Value {
    method(&rig.core, "stage.look", params)
}

/// 开场景的那几次带没带 `look`。
fn scenes(rig: &Rig) -> Vec<Value> {
    rig.core
        .received()
        .into_iter()
        .filter(|line| line["params"]["method"] == "scene")
        .map(|line| line["params"]["params"].clone())
        .filter(|scene| scene["on"] == true)
        .map(|scene| scene["look"].clone())
        .collect()
}

fn said(rig: &Rig, language: &str) -> (Value, String) {
    let status = rig.core.request(
        "method.call",
        json!({"method": "status", "language": language, "params": {}}),
    );
    let head = match language {
        "zh" => "直播画面：",
        "ja" => "配信画面：",
        _ => "Stream picture: ",
    };
    let line = status["text"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .find(|line| line.starts_with(head))
        .unwrap_or_else(|| panic!("{status}"))
        .to_string();
    (status["screen"].clone(), line)
}

#[test]
fn the_engine_gets_a_picture_of_its_own_scene() {
    let (rig, _obs) = live("svc-look", json!({}));
    assert_eq!(scenes(&rig), [json!(true)]);
    let asked = json!({"session": "s1", "venue": "live:90001"});
    assert_eq!(look(&rig, asked.clone()), json!({"seq": 10}));
    let started = json!({"events": [{"kind": "round", "round": 1, "state": "started"}]});
    method(&rig.core, "stage.event", started.clone());
    assert_eq!(look(&rig, asked.clone()), json!({"same": true}));
    method(
        &rig.core,
        "stage.event",
        json!({"events": [{"kind": "cleared", "session": "s1", "why": "auto"}]}),
    );
    assert_eq!(look(&rig, asked.clone()), json!({"seq": 11}));
    // 别的会话、没写会话的不给；关了直播也不给。
    assert_eq!(look(&rig, json!({"session": "s9"})), json!({}));
    assert_eq!(look(&rig, json!({})), json!({}));
    method(&rig.core, "off", json!({}));
    assert_eq!(look(&rig, asked), json!({}));
}

/// 设置里关着：交场景不带 `look`，来问也回没有，不碰 OBS；开着时打开它，重交一次场景、带上 `look`，之后要得到；再关掉，马上
/// 不给，不重交。
#[test]
fn the_switch_decides_and_applies_at_once() {
    let (rig, _obs) = live("svc-look-off", json!({"live.session.screen": false}));
    let asked = json!({"session": "s1", "venue": "live:90001"});
    assert_eq!(scenes(&rig), [Value::Null]);
    assert_eq!(look(&rig, asked.clone()), json!({}));
    assert_eq!(said(&rig, "zh").0, json!({"state": "off"}));
    rig.push(&json!({"live.session.screen": true}));
    let deadline = Instant::now() + Duration::from_secs(5);
    while scenes(&rig).len() < 2 || look(&rig, asked.clone()) == json!({}) {
        assert!(Instant::now() < deadline, "not handed over again");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(scenes(&rig), [Value::Null, json!(true)]);
    rig.push(&json!({"live.session.screen": false}));
    assert_eq!(look(&rig, asked), json!({}));
    assert_eq!(scenes(&rig).len(), 2);
    method(&rig.core, "off", json!({}));
}

/// `status` 的那一句：没有打开的说怎么打开；连不上；打开了还没看过；看得到、几秒以前。三种语言都不留空，没有密码。
#[test]
fn status_tells_whether_the_ai_can_see() {
    let (rig, obs) = live("svc-look-status", json!({}));
    let on = || Found::On(Access::new(4455, Some(PASSWORD)));
    let asked = || look(&rig, json!({"session": "s1"}));
    let expect = |state: Value, part: &str| {
        let (json, line) = said(&rig, "zh");
        assert_eq!(json, state, "{line}");
        assert!(line.contains(part), "{line}");
        for language in ["zh", "en", "ja"] {
            let (_, line) = said(&rig, language);
            assert!(!line.contains('{') && !line.contains(PASSWORD), "{line}");
        }
    };
    expect(json!({"state": "ready"}), "回答以前会先看画面");
    obs.set_found(Found::Missing);
    expect(json!({"state": "missing"}), "没有找到 OBS 的配置");
    obs.set_found(Found::Off);
    asked();
    expect(
        json!({"state": "closed"}),
        "工具 → WebSocket 服务器设置 里勾选「开启 WebSocket 服务器」",
    );
    obs.set_found(on());
    expect(json!({"state": "ready"}), "已经打开");
    asked();
    let (json, line) = said(&rig, "zh");
    assert_eq!(json["state"], "seen");
    assert!(line.starts_with("直播画面：AI 看得到，上一张是 "), "{line}");
    obs.set_found(Found::On(Access::new(4456, Some(PASSWORD))));
    obs.set_up(false);
    asked();
    expect(json!({"state": "unreachable"}), "连不上 OBS");
    method(&rig.core, "off", json!({}));
}
