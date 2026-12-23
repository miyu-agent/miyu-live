//! 场景丢了的时候什么时候去问引擎（施工 LV-67）：交着场景时每 5 秒问一次，没交着的不问；核心说引擎就绪了的马上问、马上重
//! 连，不等排着的时刻。钟是手拨的，推送是假核心推的。

use std::time::Duration;

use serde_json::{Value, json};

use super::super::bus::ASK_MS;
use super::auto::{Rig, rig, wait_for};
use crate::testing::{FakeEngine, Says, calls};

fn room() -> Value {
    json!({"live.room": "90001"})
}

/// 核心推的总线名字：对话引擎就绪了没有。
fn changed(ready: bool) -> Value {
    json!({"names": [
        {"name": "stt", "kind": "provides", "package": "voice-input", "ready": true, "methods": []},
        {"name": "conversation", "kind": "provides", "package": "voice-assistant", "ready": ready,
         "methods": ["scene", "write", "status"]}
    ]})
}

/// 订阅总线的次数。
fn subscribed(rig: &Rig) -> usize {
    calls(&rig.core)
        .iter()
        .filter(|(method, params)| method == "subscribe" && *params == json!({"stream": "bus"}))
        .count()
}

/// 交着场景：满 5 秒问一次，没满不问；引擎丢了场景的这一次就重交。
#[test]
fn a_handed_scene_is_asked_about_every_5_seconds() {
    let rig = rig("svc-bus-ask", &room(), false);
    let engine = FakeEngine::install(&rig.core);
    rig.service.beat(&rig.client, false);
    wait_for("handed over", || engine.scene().is_some());
    let asked = engine.asked();
    rig.clock.advance(ASK_MS - 1);
    rig.service.beat(&rig.client, false);
    assert_eq!(engine.asked(), asked);
    rig.clock.advance(1);
    rig.service.beat(&rig.client, false);
    assert_eq!(engine.asked(), asked + 1);
    rig.service.beat(&rig.client, false);
    assert_eq!(engine.asked(), asked + 1);
    engine.restart();
    rig.clock.advance(ASK_MS);
    rig.service.beat(&rig.client, false);
    wait_for("handed over again", || engine.scene().is_some());
    assert_eq!(engine.opens().len(), 2);
}

/// 没在播、停着：时间怎么走都不问。
#[test]
fn nothing_is_asked_while_no_scene_is_handed_over() {
    let rig = rig("svc-bus-idle", &room(), false);
    *rig.room.says.lock().unwrap() = Says::NotLive;
    let engine = FakeEngine::install(&rig.core);
    rig.service.beat(&rig.client, false);
    wait_for("connected", || rig.status()["air"] == "waiting");
    let asked = engine.asked();
    for _ in 0..5 {
        rig.clock.advance(ASK_MS);
        rig.service.beat(&rig.client, false);
    }
    super::method(&rig.core, "off", json!({}));
    for rung in [false, true] {
        rig.clock.advance(ASK_MS);
        rig.service.beat(&rig.client, rung);
    }
    assert_eq!((engine.asked(), engine.opens().len()), (asked, 0));
}

/// 总线只订一次，排在头一次连引擎以前；没有直播间号的不订；核心不认的照常连；订阅掉了队的重新订。
#[test]
fn the_bus_is_followed_once_and_only_with_a_room() {
    let idle = rig("svc-bus-none", &json!({}), false);
    idle.service.beat(&idle.client, false);
    assert!(calls(&idle.core).is_empty());

    // 假核心不认 `subscribe`（回 `unknown_method`）。
    let rig = rig("svc-bus-once", &room(), false);
    let engine = FakeEngine::install(&rig.core);
    rig.start();
    wait_for("handed over", || engine.scene().is_some());
    assert_eq!(calls(&rig.core)[0].0, "subscribe");
    rig.core
        .notify("resync", json!({"stream": "package", "package": "x"}));
    rig.core.notify("resync", json!({"stream": "bus"}));
    wait_for("subscribed again", || subscribed(&rig) == 2);
}

/// 直播包比引擎先起来：在等着再试的时候核心说引擎就绪了，马上就连上，钟一下都没走；还没就绪的推送不管。
#[test]
fn a_push_that_the_engine_is_ready_reconnects_at_once() {
    let rig = rig("svc-bus-ready", &room(), false);
    let engine = FakeEngine::install(&rig.core);
    engine.away(Some(json!({"reason": "program_not_running"})));
    rig.start();
    wait_for("the first try", || rig.status()["why"].is_string());
    let asked = engine.asked();
    engine.away(None);
    rig.core.notify("bus.changed", changed(false));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(engine.asked(), asked, "not ready yet");
    rig.core.notify("bus.changed", changed(true));
    wait_for("handed over", || engine.scene().is_some());
}

/// 引擎重启过：核心说它就绪了，马上就问、马上重交，不等那 5 秒。
#[test]
fn a_push_that_the_engine_is_ready_hands_the_lost_scene_back_at_once() {
    let rig = rig("svc-bus-lost", &room(), false);
    let engine = FakeEngine::install(&rig.core);
    rig.start();
    wait_for("handed over", || engine.scene().is_some());
    engine.restart();
    rig.core.notify("bus.changed", changed(true));
    wait_for("handed over again", || engine.scene().is_some());
    assert_eq!(engine.opens().len(), 2);
}
