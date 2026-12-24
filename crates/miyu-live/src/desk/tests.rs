//! 记行的那一头对着假的核心（开发包的 `FakeCore`）：参数、先后、`no_scene` 以后重交场景并重发；排队的上限。
//! 这里的行都不判（`judged` 是假，和付费的、主播和房管的弹幕一样马上告诉引擎）；要判的见 `judged`、`order`。

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::inbox::INBOX_MAX;
use super::{Desk, Inbox, Next, Signal, Tally};
use crate::clock::ManualClock;
use crate::eventlog::EventLog;
use crate::judge::Referee;
use crate::lines::{Entry, Kind};
use crate::scene::Venue;
use crate::testing::{calls, rig};

fn venue() -> Venue {
    Venue {
        room: 90001,
        id: "live:90001".into(),
        session: "s1".into(),
    }
}

/// 不判、马上告诉引擎的一条。
fn entry(external: &str, name: &str, text: &str, kind: Kind, words: &[&str]) -> Entry {
    Entry {
        external: external.into(),
        name: name.into(),
        text: text.into(),
        kind,
        words: words.iter().map(ToString::to_string).collect(),
        judged: false,
    }
}

/// 手拨的时钟从 0 起（Unix 毫秒是 1700000000000）。
fn desk(client: &miyu_ext::Core) -> (Desk, Arc<Mutex<Tally>>) {
    let tally = Arc::new(Mutex::new(Tally::default()));
    let desk = Desk::new(
        client.clone(),
        venue(),
        Arc::new(EventLog::new(None)),
        Arc::clone(&tally),
        Arc::new(ManualClock::default()),
        Arc::new(Referee::load().unwrap()),
    );
    (desk, tally)
}

/// 旁听记进会话（身份、名字、唯一的消息编号），拿序号告诉引擎；只有付费的带 `words`；没有名字的不写 `venue.name`。
#[test]
fn each_line_is_sent_as_ambient_then_written_with_its_seq() {
    let (core, client) = rig();
    let (mut desk, tally) = desk(&client);
    desk.handle(&entry("live:u1001", "样本观众甲", "你好", Kind::Plain, &[]));
    desk.handle(&entry(
        "live:u1002",
        "样本观众乙",
        "(gift: 小花花 x1, 5 yuan)",
        Kind::Paid,
        &["样本观众乙"],
    ));
    desk.handle(&entry("live:anon", "", "嗯", Kind::Named, &[]));
    let got = calls(&core);
    let methods: Vec<&str> = got.iter().map(|(method, _)| method.as_str()).collect();
    assert_eq!(
        methods,
        [
            "session.send",
            "bus.call",
            "session.send",
            "bus.call",
            "session.send",
            "bus.call"
        ]
    );
    let first = &got[0].1;
    assert_eq!(first["session"], "s1");
    assert_eq!(first["text"], "你好");
    assert_eq!(first["as"], json!({"external": "live:u1001"}));
    assert_eq!(first["venue"]["ambient"], true);
    assert_eq!(first["venue"]["name"], "样本观众甲");
    assert_ne!(first["venue"]["msg"], got[2].1["venue"]["msg"]);
    assert_eq!(
        got[1].1,
        json!({"name": "conversation", "method": "write",
               "params": {"seq": 10, "from": "样本观众甲", "text": "你好", "kind": "plain",
                          "msg": "1700000000000-1", "external": "live:u1001"}})
    );
    assert_eq!(
        got[3].1["params"],
        json!({"seq": 11, "from": "样本观众乙", "text": "(gift: 小花花 x1, 5 yuan)",
               "kind": "paid", "words": ["样本观众乙"], "msg": "1700000000000-2",
               "external": "live:u1002"})
    );
    assert!(got[4].1["venue"].get("name").is_none());
    assert_eq!(got[5].1["params"]["from"], "live:anon");
    assert_eq!(got[5].1["params"]["kind"], "named");
    assert_eq!(tally.lock().unwrap().written, 3);
}

/// 引擎的宿主重启了：`write` 回 `no_scene`，重新交场景、报插件，这一条重发一次。
#[test]
fn no_scene_hands_the_scene_over_again_and_resends_once() {
    let (core, client) = rig();
    let refused = Arc::new(AtomicU64::new(1));
    let left = Arc::clone(&refused);
    core.answer("bus.call", move |params| match params["method"].as_str() {
        Some("write") if left.fetch_sub(1, Ordering::SeqCst) == 1 => Err(
            json!({"code": -32010, "message": "no scene", "data": {"reason": "method_failed", "code": "no_scene"}}),
        ),
        Some("scene") => Ok(json!({"plugins": ["voice-assistant-silent"], "names": ["小助手"]})),
        Some("status") => Ok(json!({"plain_after_ms": 0})),
        _ => Ok(json!({})),
    });
    let (mut desk, tally) = desk(&client);
    desk.handle(&entry("live:u1001", "样本观众甲", "在吗", Kind::Plain, &[]));
    let got = calls(&core);
    let steps: Vec<String> = got
        .iter()
        .map(|(method, params)| match params["method"].as_str() {
            Some(short) => format!("{method}:{short}"),
            None => method.clone(),
        })
        .collect();
    assert_eq!(
        steps,
        [
            "session.send",
            "bus.call:write",
            "bus.call:scene",
            "bus.call:status",
            "venue.plugins",
            "bus.call:write"
        ]
    );
    assert_eq!(
        got[2].1["params"],
        json!({"on": true, "venue": "live:90001", "session": "s1", "owner": "live:owner", "notify": "stage",
               "plain_after_ms": 0, "look": true})
    );
    assert_eq!(
        got[4].1,
        json!({"venue": "live:90001", "on": ["voice-assistant-silent"]})
    );
    assert_eq!(got[1].1, got[5].1);
    let tally = *tally.lock().unwrap();
    assert_eq!(
        (tally.written, tally.rescened, tally.write_failed),
        (1, 1, 0)
    );
}

/// 别的错（引擎没装）不重交；记进会话失败的不告诉引擎。
#[test]
fn other_refusals_are_counted() {
    let (core, client) = rig();
    core.answer("bus.call", |_| {
        Err(json!({"code": -32010, "message": "none", "data": {"reason": "no_provider"}}))
    });
    let (mut desk, tally) = desk(&client);
    desk.handle(&entry("live:u1", "甲", "一", Kind::Plain, &[]));
    core.answer("session.send", |_| {
        Err(json!({"code": -32010, "message": "x", "data": {"reason": "session_not_found"}}))
    });
    desk.handle(&entry("live:u1", "甲", "二", Kind::Plain, &[]));
    let methods: Vec<String> = calls(&core).into_iter().map(|(method, _)| method).collect();
    assert_eq!(methods, ["session.send", "bus.call", "session.send"]);
    let tally = *tally.lock().unwrap();
    assert_eq!(
        (tally.write_failed, tally.send_failed, tally.rescened),
        (1, 1, 0)
    );
}

/// 要记的先不取（等会话压完再交场景，施工 LV-74）：别的照取，要记的留着，来了要记的也不接着等；之后照先后取得到。
#[test]
fn held_lines_stay_in_the_inbox() {
    let inbox = Inbox::default();
    let short = std::time::Duration::from_millis(20);
    inbox.push(entry("live:u1", "甲", "一", Kind::Plain, &[]));
    inbox.push(entry("live:u1", "甲", "二", Kind::Paid, &[]));
    inbox.signal(Signal::Air);
    assert!(matches!(inbox.next(short, true), Next::Signal(Signal::Air)));
    assert!(matches!(inbox.next(short, true), Next::Idle));
    assert_eq!(inbox.pop().unwrap().text, "一");
    assert_eq!(inbox.pop().unwrap().text, "二");
}

/// 排满了丢最旧的不付费的；全是付费的丢新来的不付费的、照收付费的；关了以后不收、取完是 `None`。
#[test]
fn the_inbox_is_bounded_and_keeps_paid_lines() {
    let inbox = Inbox::default();
    inbox.push(entry("live:u1", "甲", "付费", Kind::Paid, &[]));
    for n in 0..INBOX_MAX {
        inbox.push(entry("live:u2", "乙", &format!("{n}"), Kind::Plain, &[]));
    }
    assert_eq!(inbox.dropped(), 1);
    assert_eq!(inbox.pop().unwrap().text, "付费");
    assert_eq!(inbox.pop().unwrap().text, "1", "the oldest plain one went");
    let full = Inbox::default();
    for _ in 0..INBOX_MAX {
        full.push(entry("live:u1", "甲", "付费", Kind::Paid, &[]));
    }
    full.push(entry("live:u2", "乙", "普通", Kind::Plain, &[]));
    full.push(entry("live:u3", "丙", "又付费", Kind::Paid, &[]));
    let texts: Vec<String> =
        std::iter::from_fn(|| full.pop_front().map(|entry| entry.text)).collect();
    assert_eq!(texts.len(), INBOX_MAX);
    assert_eq!(texts.last().map(String::as_str), Some("又付费"));
    assert!(!texts.iter().any(|text| text == "普通"));
    inbox.close();
    inbox.push(entry("live:u1", "甲", "关了以后", Kind::Plain, &[]));
    assert_eq!(inbox.pop(), None);
}

/// 平台消息编号带进程起来的时刻，同一个进程里一条一个。
#[test]
fn message_ids_are_unique() {
    let (core, client) = rig();
    let (mut desk, _) = desk(&client);
    for _ in 0..3 {
        desk.handle(&entry("live:u1", "甲", "一", Kind::Plain, &[]));
    }
    let ids: Vec<Value> = calls(&core)
        .into_iter()
        .filter(|(method, _)| method == "session.send")
        .map(|(_, params)| params["venue"]["msg"].clone())
        .collect();
    assert_eq!(
        ids,
        [
            json!("1700000000000-1"),
            json!("1700000000000-2"),
            json!("1700000000000-3")
        ]
    );
}

/// 重交场景（`no_scene` 以后）带着同一份禁词，并照样查 `status` 的个数。
#[test]
fn a_rescene_carries_the_banned_words() {
    let (core, client) = rig();
    let refused = Arc::new(AtomicU64::new(1));
    let left = Arc::clone(&refused);
    core.answer("bus.call", move |params| match params["method"].as_str() {
        Some("write") if left.fetch_sub(1, Ordering::SeqCst) == 1 => Err(
            json!({"code": -32010, "message": "no scene", "data": {"reason": "method_failed", "code": "no_scene"}}),
        ),
        Some("scene") => Ok(json!({"plugins": ["voice-assistant-silent"], "names": []})),
        Some("status") => Ok(json!({"banned": 1, "plain_after_ms": 0})),
        _ => Ok(json!({})),
    });
    let (desk, tally) = desk(&client);
    let mut desk = desk.banned(vec!["样本禁词".to_string()]);
    desk.handle(&entry("live:u1001", "样本观众甲", "在吗", Kind::Plain, &[]));
    let got = calls(&core);
    let scene = got
        .iter()
        .find(|(_, params)| params["method"] == "scene")
        .unwrap();
    assert_eq!(scene.1["params"]["banned"], json!(["样本禁词"]));
    assert!(got.iter().any(|(_, params)| params["method"] == "status"));
    assert_eq!(tally.lock().unwrap().written, 1);
}

mod court;
mod guard;
mod judged;
mod order;
