//! 接弹幕（施工 LV-35 丙、戊）：`status` 的那一句和 JSON 的 `reply`，流量里的判断和引擎排满；旧的键 `live.pace.talk`、
//! `live.pace.budget` 不认；开着时推来 `reply.judge` 改了，之后的弹幕照新的；`off` 时判官的回答扣着，`off` 马上回来，
//! 之后放开的回答不引起 `conversation.write`。

use std::sync::Arc;
use std::time::{Duration, Instant};

use miyu_ext::Extension;
use serde_json::{Map, Value, json};

use super::{Rig, method, rig};
use crate::clock::SystemClock;
use crate::pump::tests::chat;
use crate::testdir::TempDir;
use crate::testing::{FakePassport, FakeRoom, FakeVault, HeldCore, Hold};

/// 判官答该接。
const YES: &str = r#"{"relevance": 7, "willingness": 7, "social": 7, "timing": 7, "continuity": 7, "should_reply": true, "to_bot": false, "substance": true, "severity": 0, "reason": "样本"}"#;

fn lines(status: &Value) -> Vec<String> {
    status["text"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

fn line_starting(status: &Value, head: &str) -> String {
    lines(status)
        .into_iter()
        .find(|line| line.starts_with(head))
        .unwrap_or_else(|| panic!("no line starting with {head}: {status}"))
}

/// 最多等 5 秒；等不到的说是在等什么。
fn wait_for(label: &str, what: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !what() {
        assert!(Instant::now() < deadline, "waited 5 s for {label}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn sent(received: &[Value], method: &str) -> Vec<Value> {
    received
        .iter()
        .filter(|line| line["method"] == method)
        .map(|line| line["params"].clone())
        .collect()
}

fn writes(received: &[Value]) -> Vec<Value> {
    sent(received, "bus.call")
        .into_iter()
        .filter(|params| params["method"] == "write")
        .map(|params| params["params"].clone())
        .collect()
}

/// 记进会话交从 10 起的序号；判官的几个方法照答：记录、人格、`model.call` 答该接。
fn answer_the_judge(rig: &Rig) {
    let seq = std::sync::atomic::AtomicU64::new(10);
    rig.core.answer("session.send", move |_| {
        Ok(json!({"events": [seq.fetch_add(1, std::sync::atomic::Ordering::SeqCst)]}))
    });
    rig.core.answer("venue.records", |params| {
        Ok(json!({"records": "", "current": format!("[c] row {}", params["msg"]), "count": 1}))
    });
    rig.core
        .answer("persona.read", |_| Ok(json!({"text": "样本人格"})));
    rig.core.answer("model.call", |_| {
        Ok(json!({"text": YES, "provider": "p", "model": "m", "usage": {}}))
    });
}

/// 关着：照配置说「接弹幕：由模型判断」或者「接弹幕：都接」，JSON 是 `reply.judge`；不对的值照默认。旧的话多话少的键、
/// `talk`、`share` 都没有了。
#[test]
fn off_status_tells_how_chat_is_answered() {
    for (config, value, said) in [
        (json!({}), "model", "接弹幕：由模型判断"),
        (json!({"live.reply.judge": "all"}), "all", "接弹幕：都接"),
        (
            json!({"live.reply.judge": "FAKE-VALUE", "live.pace.talk": "chatty"}),
            "model",
            "接弹幕：由模型判断",
        ),
    ] {
        let rig = rig(&format!("svc-reply-off-{value}"), config, false);
        let status = method(&rig.core, "status", json!({}));
        assert_eq!(status["on"], false);
        assert_eq!(status["reply"], json!({"judge": value}), "{status}");
        for gone in ["talk", "share", "rest"] {
            assert!(status.get(gone).is_none(), "{status}");
        }
        assert_eq!(line_starting(&status, "接弹幕："), said);
        assert!(!status.to_string().contains("话多话少"), "{status}");
    }
}

/// 开着：说「接弹幕：…」，流量里判断、要接、引擎排满都是 0（JSON 和那一句；都接的不说判断那半句）。旧的键
/// `live.pace.talk`、`live.pace.budget`（不对的值）不让 `on` 拒绝，交出去的 `plain_after_ms` 是 0。
#[test]
fn on_status_tells_the_rule_and_the_counts() {
    for (judge, line) in [
        (
            "model",
            "判断 0 次，其中要接 0 次；等判断太久没用上 0 条；引擎排满没交出去 0 条",
        ),
        ("all", "引擎排满没交出去 0 条"),
    ] {
        let config = json!({"live.room": "90001", "live.reply.judge": judge,
                            "live.pace.talk": "FAKE-VALUE", "live.pace.budget": "FAKE-VALUE"});
        let rig = rig(&format!("svc-reply-on-{judge}"), config, false);
        let on = method(&rig.core, "on", json!({"now": true}));
        assert_eq!(on["room"], 90001, "{on}");
        let scene = sent(&rig.core.received(), "bus.call")
            .into_iter()
            .find(|params| params["method"] == "scene")
            .unwrap();
        assert_eq!(scene["params"]["plain_after_ms"], 0);
        let status = method(&rig.core, "status", json!({}));
        assert_eq!(status["reply"], json!({"judge": judge}), "{status}");
        let traffic = &status["traffic"];
        assert_eq!(
            (&traffic["judged"], &traffic["accepted"], &traffic["busy"]),
            (&json!(0), &json!(0), &json!(0))
        );
        assert!(traffic.get("gate").is_none(), "{status}");
        assert_eq!(lines(&status).iter().filter(|l| **l == line).count(), 1);
        assert!(!status.to_string().contains("FAKE-VALUE"));
        assert!(!status.to_string().contains("闸放行"));
        method(&rig.core, "off", json!({}));
    }
}

/// 引擎推来的 `dropped`（施工 LV-71）：`why` 是 `late` 的在 `status` 里单独一个数（JSON 的 `engine_late` 和「给 AI 看的
/// 行」那一句的末尾，三种语言），别的原因的不数；没念的句子、等判断太久、引擎排满的数不动。
#[test]
fn status_tells_the_lines_that_waited_too_long() {
    let rig = rig("svc-reply-late", json!({"live.room": "90001"}), false);
    assert_eq!(method(&rig.core, "on", json!({"now": true}))["room"], 90001);
    let events = json!([
        {"kind": "dropped", "seq": 10, "why": "late", "at": 5},
        {"kind": "dropped", "seq": 11, "why": "late", "at": 5},
        {"kind": "dropped", "seq": 12, "why": "silent", "at": 5},
    ]);
    let got = method(&rig.core, "stage.event", json!({"events": events}));
    assert_eq!(got, json!({}));
    let status = method(&rig.core, "status", json!({}));
    let traffic = &status["traffic"];
    assert_eq!(traffic["engine_late"], 2, "{status}");
    for other in ["withheld", "late", "busy"] {
        assert_eq!(traffic[other], 0, "{other}: {status}");
    }
    let said = line_starting(&status, "给 AI 看的行：");
    assert!(
        said.ends_with("；没念的句子 0；等太久没轮到回答的 2 条"),
        "{said}"
    );
    for (language, end) in [
        ("en", "lines not answered because they waited too long 2"),
        ("ja", "順番が来ず時間切れで答えなかった行 2"),
    ] {
        let status = rig.core.request(
            "method.call",
            json!({"method": "status", "language": language, "params": {}}),
        );
        assert!(
            lines(&status).iter().any(|line| line.ends_with(end)),
            "{status}"
        );
    }
    method(&rig.core, "off", json!({}));
}

/// 开着时推来 `reply.judge` 改成都接：之前那一条问了判官，之后的不问、直接告诉引擎；改回由模型判断又问。
#[test]
fn a_pushed_rule_applies_to_later_lines() {
    let rig = rig("svc-reply-push", json!({"live.room": "90001"}), false);
    answer_the_judge(&rig);
    assert_eq!(method(&rig.core, "on", json!({"now": true}))["room"], 90001);
    rig.room.send(chat(1001, "样本观众甲", "第一条", false));
    wait_for("the first write", || {
        writes(&rig.core.received()).len() == 1
    });
    assert_eq!(sent(&rig.core.received(), "model.call").len(), 1);
    rig.push(&json!({"live.reply.judge": "all"}));
    rig.room.send(chat(1002, "样本观众乙", "第二条", false));
    wait_for("the second write", || {
        writes(&rig.core.received()).len() == 2
    });
    assert_eq!(
        sent(&rig.core.received(), "model.call").len(),
        1,
        "not asked"
    );
    let status = method(&rig.core, "status", json!({}));
    assert_eq!(line_starting(&status, "接弹幕："), "接弹幕：都接");
    rig.push(&json!({"live.reply.judge": "model"}));
    rig.room.send(chat(1003, "样本观众丙", "第三条", false));
    wait_for("the third write", || {
        writes(&rig.core.received()).len() == 3
    });
    assert_eq!(sent(&rig.core.received(), "model.call").len(), 2);
    method(&rig.core, "off", json!({}));
}

/// `off` 时判官的回答扣着：`off` 马上回来（不等判官的时限）；之后放开的回答不引起 `conversation.write`。
#[test]
fn off_does_not_wait_for_a_held_judge() {
    let dir = TempDir::new("svc-reply-off-held");
    crate::intro::record(Some(dir.path()), "s1", false);
    let room = FakeRoom::default();
    let service = super::Service::new(
        Some(dir.path()),
        Arc::new(room.clone()),
        Arc::new(FakePassport::default()),
        Arc::new(FakeVault::default()),
        Arc::new(SystemClock::default()),
        false,
    );
    let mut ext = Extension::new("t", "0");
    // 不起自动开的线程（施工 LV-40）：这里自己调 `on`。
    service.handlers(&mut ext);
    let mut config = Map::new();
    config.insert("live.room".into(), json!("90001"));
    let (core, _client) = HeldCore::start(ext, &config);
    let hold = Arc::new(Hold::default());
    core.answer("venue.session", |_| {
        Ok(json!({"session": "s1", "created": false}))
    });
    core.answer("venue.plugins", |_| Ok(json!({})));
    core.answer("session.send", |_| Ok(json!({"events": [10]})));
    core.answer("venue.records", |_| {
        Ok(json!({"records": "", "current": "[c] row 10"}))
    });
    core.answer("persona.read", |_| Ok(json!({"text": ""})));
    let gate = Arc::clone(&hold);
    core.answer("model.call", move |_| {
        gate.wait("10", Duration::from_secs(8));
        Ok(json!({"text": YES, "provider": "p", "model": "m"}))
    });
    core.answer("bus.call", |params| match params["method"].as_str() {
        Some("status") => Ok(json!({"plain_after_ms": 0})),
        _ => Ok(json!({"plugins": [], "names": []})),
    });
    // `on` 带 `now`（施工 LV-64 复核：不带的照在不在播算，这里的假直播间什么都不说）。
    let call = |name: &str| {
        let params = if name == "on" {
            json!({"now": true})
        } else {
            json!({})
        };
        core.request(
            "method.call",
            &json!({"method": name, "language": "zh", "params": params}),
        )
    };
    assert_eq!(call("on")["room"], 90001);
    room.send(chat(1001, "样本观众甲", "主播好", false));
    hold.wait_inside(1, Duration::from_secs(5));
    let began = Instant::now();
    let off = call("off");
    let took = began.elapsed();
    assert_eq!(off["off"], true, "{off}");
    assert!(took < Duration::from_secs(2), "off took {took:?}");
    hold.release_all();
    wait_for("the judge to answer", || hold.inside() == 0);
    std::thread::sleep(Duration::from_millis(200));
    let received: Vec<Value> = core
        .calls()
        .into_iter()
        .map(|(method, params)| json!({"method": method, "params": params}))
        .collect();
    assert!(writes(&received).is_empty(), "{:?}", writes(&received));
    assert_eq!(sent(&received, "model.call").len(), 1);
}
