//! 找回来的直播会话，压成了才设上下文上限（施工 LV-74）：只在没在播、场景没交着的时候压；要交场景的一刻也不等，还在压的先叫停；
//! 下播、场景关了以后接着压。`Stage` 都拿着先后的锁叫，和服务一样。

use std::sync::{Arc, Mutex};

use live_event::Event;
use serde_json::{Value, json};

use super::air::{Rig, rig, settle, wait_for};
use super::{OnError, all};
use crate::air::{SETTLE_MS, View};
use crate::cap::PROBE_MS;
use crate::cap::tests::{Now, compact, interrupt, refusal};
use crate::testing::Says;

const COMPACT: &str = "session.compact";
const INTERRUPT: &str = "session.interrupt";

/// 找回来的会话 `s1`，有能压的。
fn found(name: &str, says: Says) -> (Rig, Arc<Mutex<Now>>) {
    let rig = rig(name, says);
    rig.core.answer("venue.session", |_| {
        Ok(json!({"session": "s1", "created": false}))
    });
    let now = Arc::new(Mutex::new(Now::Full));
    let answering = Arc::clone(&now);
    rig.core.answer(COMPACT, move |_| compact(&answering));
    let answering = Arc::clone(&now);
    rig.core.answer(INTERRUPT, move |_| interrupt(&answering));
    (rig, now)
}

/// 自己连，和服务一样拿着先后的锁。
fn connect(rig: &Rig) {
    let _turn = rig.stage.turn();
    rig.connect(&all());
}

/// `miyu live on --now`。
fn on_now(rig: &Rig) {
    let _turn = rig.stage.turn();
    rig.stage
        .on(&rig.client, Some(90001), &all(), None)
        .unwrap();
}

fn off(rig: &Rig) {
    let _turn = rig.stage.turn();
    rig.stage.off(&rig.client);
}

/// 一秒一秒地拨钟，等到 `what`：探的那一下可能正好在路上，只拨一次会错过。
fn tick_until(rig: &Rig, label: &str, what: impl Fn() -> bool) {
    wait_for(label, || {
        rig.clock.advance(PROBE_MS);
        std::thread::sleep(std::time::Duration::from_millis(20));
        what()
    });
}

/// 过几秒，记行的那一头转上几圈。
fn a_while(rig: &Rig) {
    for _ in 0..3 {
        rig.clock.advance(PROBE_MS);
        settle();
    }
}

/// 第 `n` 次（从 0 数）调 `step` 排在第几个。
fn at(rig: &Rig, step: &str, n: usize) -> usize {
    let steps = rig.steps();
    let mut found = steps.iter().enumerate().filter(|(_, one)| *one == step);
    found.nth(n).unwrap().0
}

/// 设上限的那几次。
fn capped(rig: &Rig) -> Vec<Value> {
    let calls = rig.core.calls().into_iter();
    calls
        .filter(|(name, params)| name == "session.configure" && params.get("context").is_some())
        .map(|(_, params)| params["context"].clone())
        .collect()
}

fn said(rig: &Rig) -> Vec<Value> {
    rig.logged("context")
        .into_iter()
        .filter_map(|line| line.get("compact").cloned())
        .collect()
}

/// 下播，等到场景关了。
fn end(rig: &Rig) {
    let heard = rig.logged("live").len();
    rig.room.send(Event::LiveEnd);
    wait_for("heard", || rig.logged("live").len() == heard + 1);
    let closed = rig.count("scene:false");
    tick_until(rig, "closed", || rig.count("scene:false") == closed + 1);
}

/// 压完，等到设上限。
fn finish(rig: &Rig, now: &Mutex<Now>) {
    *now.lock().unwrap() = Now::Empty;
    tick_until(rig, "the limit", || capped(rig).len() == 1);
    assert_eq!(capped(rig), [json!(crate::cap::CONTEXT)]);
}

/// 连上时已经在播：马上交，交以前没有压过、没有设过；播着的时候一直不压。下播还没过 10 秒的也不压；场景关了才压，压完才设。
#[test]
fn a_live_room_gets_the_scene_at_once_and_is_compacted_afterwards() {
    let (rig, now) = found("cap-live", Says::Live);
    connect(&rig);
    wait_for("the scene", || rig.count("scene:true") == 1);
    a_while(&rig);
    rig.room.send(Event::LiveEnd);
    wait_for("heard", || rig.logged("live").len() == 1);
    a_while(&rig);
    assert_eq!(rig.count("scene:false"), 0, "ten seconds are not over");
    assert_eq!(rig.count(COMPACT), 0);
    assert_eq!(rig.count(INTERRUPT), 0);
    assert!(capped(&rig).is_empty());
    rig.clock.advance(SETTLE_MS);
    tick_until(&rig, "it starts", || rig.count(COMPACT) > 0);
    assert!(at(&rig, "scene:false", 0) < at(&rig, COMPACT, 0));
    assert!(capped(&rig).is_empty(), "still compacting");
    finish(&rig, &now);
    assert_eq!(said(&rig), [json!("started"), json!("done")]);
    off(&rig);
}

/// 读不到在不在播的当成在播：不压。
#[test]
fn an_unknown_room_is_not_compacted() {
    let (rig, _now) = found("cap-unknown", Says::Unknown);
    connect(&rig);
    wait_for("the scene", || rig.count("scene:true") == 1);
    a_while(&rig);
    assert_eq!(rig.count(COMPACT), 0);
    off(&rig);
}

/// 播着的时候场景丢了、一时重交不成：场景没交着，可是还在播，不压。
#[test]
fn a_lost_scene_is_not_a_reason_to_compact() {
    let (rig, _now) = found("cap-lost", Says::Live);
    connect(&rig);
    wait_for("the scene", || rig.logged("air").len() == 1);
    rig.core
        .answer("bus.call", |_| Err(refusal("not_connected")));
    rig.stage.hand_anew();
    wait_for("refused", || !rig.logged("scene").is_empty());
    a_while(&rig);
    assert!(!rig.stage.has_scene("s1"));
    assert_eq!(rig.count(COMPACT), 0);
    off(&rig);
}

/// 没在播：读到没在播就压，压完设上限；之后开播马上交，不再压、不叫停。关了再连也不再压、不再设。
#[test]
fn it_is_done_before_the_stream_starts() {
    let (rig, now) = found("cap-early", Says::NotLive);
    connect(&rig);
    wait_for("it starts", || rig.count(COMPACT) == 1);
    assert!(capped(&rig).is_empty(), "still compacting");
    finish(&rig, &now);
    *now.lock().unwrap() = Now::Full;
    let compacts = rig.count(COMPACT);
    rig.room.send(Event::LiveStart);
    wait_for("the scene", || rig.count("scene:true") == 1);
    end(&rig);
    off(&rig);
    connect(&rig);
    wait_for("waiting", || rig.air() == View::Waiting);
    a_while(&rig);
    assert_eq!((rig.count(COMPACT), capped(&rig).len()), (compacts, 1));
    assert_eq!(rig.count(INTERRUPT), 0);
    off(&rig);
}

/// 压到一半开播：先叫停再交，播着的时候不压；下播以后自己接着压，压完才设上限。
#[test]
fn a_stream_that_starts_stops_the_compaction_first() {
    let (rig, now) = found("cap-half", Says::NotLive);
    connect(&rig);
    wait_for("it starts", || !said(&rig).is_empty());
    rig.room.send(Event::LiveStart);
    wait_for("the scene", || rig.count("scene:true") == 1);
    assert_eq!(rig.count(INTERRUPT), 1);
    assert!(at(&rig, INTERRUPT, 0) < at(&rig, "scene:true", 0));
    let compacts = rig.count(COMPACT);
    a_while(&rig);
    assert_eq!(rig.count(COMPACT), compacts, "not while live");
    assert!(capped(&rig).is_empty());
    end(&rig);
    tick_until(&rig, "it starts over", || said(&rig).len() == 3);
    assert!(capped(&rig).is_empty(), "still compacting");
    finish(&rig, &now);
    let all = ["started", "interrupted", "started", "done"];
    assert_eq!(said(&rig), all.map(|one| json!(one)));
    assert_eq!(rig.count(INTERRUPT), 1);
    off(&rig);
}

/// 压完了、还没探到就开播：叫停回 `not_running`，照样马上交；下播以后补上上限。
#[test]
fn a_compaction_that_just_finished_is_set_after_the_stream() {
    let (rig, now) = found("cap-just-done", Says::NotLive);
    connect(&rig);
    wait_for("it starts", || !said(&rig).is_empty());
    *now.lock().unwrap() = Now::Empty;
    rig.room.send(Event::LiveStart);
    wait_for("the scene", || rig.count("scene:true") == 1);
    assert!(capped(&rig).is_empty());
    end(&rig);
    finish(&rig, &now);
    let all = ["started", "not_running", "nothing_to_compact"];
    assert_eq!(said(&rig), all.map(|one| json!(one)));
    off(&rig);
}

/// 人手动开（`miyu live on --now`）：命令回来以前就交了。头一次就这样开的没有压过，不用叫停；连着、压到一半才这样开的先叫停。
/// 一直交着，所以一直不压。
#[test]
fn on_by_hand_hands_over_before_it_returns() {
    for first in [true, false] {
        let (rig, _now) = found(&format!("cap-forced-{first}"), Says::NotLive);
        if !first {
            connect(&rig);
            wait_for("it starts", || !said(&rig).is_empty());
        }
        on_now(&rig);
        assert_eq!(rig.count("scene:true"), 1, "at once");
        assert_eq!(rig.air(), View::Forced);
        let compacts = usize::from(!first);
        assert_eq!(rig.count(INTERRUPT), compacts);
        if !first {
            assert!(at(&rig, INTERRUPT, 0) < at(&rig, "scene:true", 0));
        }
        a_while(&rig);
        assert_eq!(rig.count(COMPACT), compacts);
        assert!(capped(&rig).is_empty());
        off(&rig);
    }
}

/// 压到一半关了再连（换到别的直播间再回来也走这里）：认得是这里开始的。连不上的、已经在播的，都先叫停再交，一次就够。
#[test]
fn a_new_connection_still_knows_the_compaction() {
    let (rig, _now) = found("cap-reconnect", Says::NotLive);
    connect(&rig);
    wait_for("it starts", || !said(&rig).is_empty());
    off(&rig);
    *rig.room.fail.lock().unwrap() = Some("no such room".into());
    let got = {
        let _turn = rig.stage.turn();
        let stage = &rig.stage;
        stage.connect(&rig.client, Some(90001), &all(), None)
    };
    assert_eq!(
        got.unwrap_err(),
        OnError::Connect("no such room".into()),
        "the opener fails once"
    );
    assert_eq!(rig.count(INTERRUPT), 0, "it goes on while nobody is live");
    *rig.room.says.lock().unwrap() = Says::Live;
    connect(&rig);
    wait_for("the scene", || rig.count("scene:true") == 1);
    assert_eq!(rig.count(INTERRUPT), 1);
    assert!(at(&rig, INTERRUPT, 0) < at(&rig, "scene:true", 0));
    off(&rig);
}

/// 压不了（核心回别的错）、又被收下：这一次连接里不再试，不设上限；开播照常交。
#[test]
fn a_failed_compaction_is_not_tried_again_on_this_connection() {
    for again in [true, false] {
        let (rig, now) = found(&format!("cap-failed-{again}"), Says::NotLive);
        connect(&rig);
        wait_for("it starts", || !said(&rig).is_empty());
        *now.lock().unwrap() = if again { Now::Full } else { Now::Broken };
        tick_until(&rig, "given up", || rig.count(COMPACT) == 2);
        a_while(&rig);
        assert_eq!(rig.count(COMPACT), 2);
        assert_eq!(rig.count(INTERRUPT), usize::from(again));
        rig.room.send(Event::LiveStart);
        wait_for("the scene", || rig.count("scene:true") == 1);
        assert_eq!(rig.count(INTERRUPT), usize::from(again));
        assert!(capped(&rig).is_empty());
        off(&rig);
    }
}

/// 压到一半会话被删了：探到没有了就不再管它；开播时重开的新会话造好就设上限，不压，场景交给新的。
#[test]
fn a_session_deleted_while_compacting_is_replaced() {
    let (rig, _now) = found("cap-deleted", Says::NotLive);
    connect(&rig);
    wait_for("it starts", || !said(&rig).is_empty());
    rig.core
        .answer(COMPACT, |_| Err(refusal("session_not_found")));
    rig.core.answer("bus.call", |params| {
        if params["params"]["session"] == "s1" {
            return Err(json!({"code": -32010, "message": "no",
                              "data": {"reason": "method_failed", "code": "session_not_found"}}));
        }
        Ok(json!({"plain_after_ms": 0, "plugins": [], "names": ["小助手"]}))
    });
    rig.core.answer("venue.session", |_| {
        Ok(json!({"session": "s2", "created": true}))
    });
    tick_until(&rig, "forgotten", || said(&rig).len() == 2);
    rig.room.send(Event::LiveStart);
    wait_for("the new session", || {
        rig.stage.snapshot().unwrap().venue.session == "s2" && rig.count("venue.plugins") == 1
    });
    assert_eq!(capped(&rig).len(), 1);
    let calls = rig.core.calls();
    let set = calls
        .iter()
        .find(|(_, params)| params.get("context").is_some());
    assert_eq!(set.unwrap().1["session"], "s2");
    let compacts = rig.count(COMPACT);
    a_while(&rig);
    assert_eq!(rig.count(COMPACT), compacts);
    assert_eq!(rig.count(INTERRUPT), 0);
    off(&rig);
}
