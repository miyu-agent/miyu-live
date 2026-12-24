//! 给找回来的直播会话第一次设上下文上限以前先压一次（施工 LV-74）：连上就设、就压，不等开播；要交场景的时候还没压完的，压完
//! 才交，这当中来的弹幕、礼物留着，交了再记；超时、出错照常交；人手动开的也等，命令马上回来；连不上重来的照样等。

use std::sync::{Arc, Mutex};

use live_event::{Event, SuperChat, User, Yuan};
use serde_json::{Value, json};

use super::air::{Rig, rig, settle, wait_for};
use super::{FakeRoom, OnError, all};
use crate::air::View;
use crate::cap::tests::{Now, compact};
use crate::cap::{PROBE_MS, WAIT_MS};
use crate::pump::tests::chat;
use crate::testing::Says;

/// 找回来的会话 `s1`，有能压的。
fn found(name: &str, says: Says) -> (Rig, Arc<Mutex<Now>>) {
    let rig = rig(name, says);
    rig.core.answer("venue.session", |_| {
        Ok(json!({"session": "s1", "created": false}))
    });
    let now = Arc::new(Mutex::new(Now::Full));
    let answering = Arc::clone(&now);
    rig.core
        .answer("session.compact", move |_| compact(&answering));
    (rig, now)
}

fn compacts(rig: &Rig) -> usize {
    rig.count("session.compact")
}

/// 第一次调 `step` 排在第几个。
fn at(rig: &Rig, step: &str) -> usize {
    rig.steps().iter().position(|one| one == step).unwrap()
}

fn said(rig: &Rig) -> Vec<Value> {
    rig.logged("context")
        .into_iter()
        .filter_map(|line| line.get("compact").cloned())
        .collect()
}

/// 连上时已经在播：先设、先压，没压完不交；这当中来的弹幕、醒目留言不丢，压完、交了场景以后照先后记、交。
#[test]
fn a_live_room_gets_the_scene_after_the_compaction() {
    let (rig, now) = found("cap-live", Says::Live);
    rig.connect(&all());
    assert_eq!(compacts(&rig), 1, "it starts while connecting");
    wait_for("live", || rig.air() == View::Live);
    rig.room.send(chat(1001, "样本观众甲", "主播好", false));
    rig.room.send(Event::SuperChat(SuperChat {
        user: User::new(1003, "样本观众丙".into()),
        text: "加油".into(),
        price: Yuan::from_yuan(30),
        id: 1,
    }));
    settle();
    rig.clock.advance(PROBE_MS);
    wait_for("the second probe", || compacts(&rig) == 2);
    settle();
    assert_eq!(rig.count("scene:true"), 0, "still compacting");
    assert_eq!(rig.count("session.send"), 0);
    *now.lock().unwrap() = Now::Empty;
    rig.clock.advance(PROBE_MS);
    wait_for("both lines", || {
        rig.stage.snapshot().unwrap().tally.written == 2
    });
    assert_eq!(rig.count("scene:true"), 1);
    assert!(at(&rig, "session.compact") < at(&rig, "scene:true"));
    assert!(at(&rig, "scene:true") < at(&rig, "session.send"));
    assert_eq!(rig.off_air(), 0, "nothing was lost");
    assert_eq!(compacts(&rig), 3);
    assert_eq!(said(&rig), [json!("started"), json!("done")]);
    // 关了再连：设过了，不再设、不再压，马上交。
    rig.stage.off(&rig.client);
    let configured = rig.count("session.configure");
    rig.connect(&all());
    wait_for("the scene again", || rig.count("scene:true") == 2);
    assert_eq!(rig.count("session.configure"), configured);
    assert_eq!(compacts(&rig), 3);
    rig.stage.off(&rig.client);
}

/// 没在播：连上就压，压完以后开播，马上交，不再探。
#[test]
fn it_is_done_before_the_stream_starts() {
    let (rig, now) = found("cap-early", Says::NotLive);
    rig.connect(&all());
    assert_eq!(compacts(&rig), 1);
    wait_for("waiting", || rig.air() == View::Waiting);
    *now.lock().unwrap() = Now::Empty;
    rig.clock.advance(PROBE_MS);
    wait_for("done", || said(&rig).len() == 2);
    rig.clock.advance(100 * PROBE_MS);
    *now.lock().unwrap() = Now::Full;
    rig.room.send(Event::LiveStart);
    wait_for("the scene", || rig.count("scene:true") == 1);
    assert_eq!(compacts(&rig), 2, "new content is not compacted again");
    rig.stage.off(&rig.client);
}

/// 压完了：探到就交。探的那一下可能正好在路上，回来的还是「在压」，所以多拨几次钟；离 [`WAIT_MS`] 还远，不会是等满了才交的。
fn probed(rig: &Rig) {
    for _ in 0..5 {
        rig.clock.advance(PROBE_MS);
        settle();
        if rig.count("scene:true") == 1 {
            return;
        }
    }
    wait_for("the scene", || rig.count("scene:true") == 1);
}

/// 一直压不完：从要交的时候起等满 `WAIT_MS` 照常交，后台日志记一条。
#[test]
fn a_slow_compaction_does_not_keep_the_scene_forever() {
    let (rig, _now) = found("cap-slow", Says::Live);
    rig.connect(&all());
    wait_for("live", || rig.air() == View::Live);
    settle();
    rig.clock.advance(WAIT_MS - 1);
    settle();
    assert_eq!(rig.count("scene:true"), 0);
    rig.clock.advance(1);
    wait_for("the scene", || rig.count("scene:true") == 1);
    assert_eq!(said(&rig), [json!("started"), json!("timeout")]);
    rig.stage.off(&rig.client);
}

/// 压不了（核心回别的错）：不等，照常交，后台日志记一条。
#[test]
fn a_refused_compaction_does_not_hold_the_scene() {
    let (rig, now) = found("cap-refused", Says::Live);
    *now.lock().unwrap() = Now::Broken;
    rig.connect(&all());
    wait_for("the scene", || rig.count("scene:true") == 1);
    assert_eq!(compacts(&rig), 1);
    assert_eq!(said(&rig), [json!("needs_approval")]);
    rig.stage.off(&rig.client);
}

/// 人手动开（`miyu live on --now`），会话还在压：命令马上回来，算人手动开的，压完才交。头一次就这样开的、连着等开播的时候
/// 才这样开的，都一样。
#[test]
fn on_by_hand_returns_at_once_and_waits_for_the_compaction() {
    for first in [true, false] {
        let (rig, now) = found(&format!("cap-forced-{first}"), Says::NotLive);
        if !first {
            rig.connect(&all());
            wait_for("waiting", || rig.air() == View::Waiting);
        }
        rig.stage
            .on(&rig.client, Some(90001), &all(), None)
            .unwrap();
        assert_eq!(rig.air(), View::Forced);
        settle();
        assert_eq!(rig.count("scene:true"), 0, "still compacting");
        *now.lock().unwrap() = Now::Empty;
        probed(&rig);
        assert_eq!(rig.air(), View::Forced);
        rig.stage.off(&rig.client);
        assert_eq!(rig.count("scene:false"), 1);
    }
}

/// 设了、开始压了，直播间却没连上：重来的时候不再设，还是等压完才交。
#[test]
fn a_failed_connection_does_not_forget_the_compaction() {
    let (rig, now) = found("cap-reconnect", Says::Live);
    let room: &FakeRoom = &rig.room;
    *room.fail.lock().unwrap() = Some("no such room".into());
    let got = rig
        .stage
        .connect(&rig.client, Some(90001), &all(), None)
        .unwrap_err();
    assert_eq!(got, OnError::Connect("no such room".into()));
    let configured = rig.count("session.configure");
    rig.connect(&all());
    wait_for("live", || rig.air() == View::Live);
    settle();
    assert_eq!(rig.count("scene:true"), 0, "still compacting");
    *now.lock().unwrap() = Now::Empty;
    probed(&rig);
    assert_eq!(rig.count("session.configure"), configured, "set once");
    rig.stage.off(&rig.client);
}
