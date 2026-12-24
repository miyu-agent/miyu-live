//! `on` 的每一步失败时收回已经做的；开着的时候事件一路进会话；`off` 以后再来的不进；记行慢的时候事件照样进筛子。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use miyu_ext::FakeCore;
use serde_json::json;

use super::{OnError, Stage};
use crate::clock::SystemClock;
use crate::eventlog::EventLog;
use crate::pump::tests::chat;
use crate::reply::{Judge, Rules};
use crate::scene::Refused;
use crate::settings::Settings;
use crate::testing::{FakeRoom, calls, fake_credentials, rig};

/// 都接的配置（施工 LV-35）：这些测试看的是一条弹幕一路进会话、告诉引擎，不问判官。
fn all() -> Settings {
    Settings {
        reply: Rules {
            judge: Judge::All,
            ..Rules::default()
        },
        ..Settings::default()
    }
}

fn stage(room: &FakeRoom) -> Stage {
    Stage::new(
        Arc::new(room.clone()),
        Arc::new(EventLog::new(None)),
        Arc::new(SystemClock::default()),
    )
}

/// 调用写成「方法」或者「bus.call:短名:on」，好比先后。
fn steps(core: &FakeCore) -> Vec<String> {
    calls(core)
        .into_iter()
        .map(|(method, params)| match params["method"].as_str() {
            Some("scene") => format!("{method}:scene:{}", params["params"]["on"]),
            Some(short) => format!("{method}:{short}"),
            None => method,
        })
        .collect()
}

fn wait_for(what: impl Fn() -> bool) {
    let began = Instant::now();
    while !what() && began.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(what(), "waited 5 s");
}

fn refuse(core: &FakeCore, method: &str, reason: &str) {
    let reason = reason.to_string();
    core.answer(method, move |_| {
        Err(json!({"code": -32010, "message": "no", "data": {"reason": reason}}))
    });
}

/// 一路做下来：造会话（新的记说明）、交场景、报插件、连直播间；弹幕进会话、告诉引擎；`off` 关场景，之后的不进。
#[test]
fn on_hands_over_and_off_stops_the_lines() {
    let (core, client) = rig();
    let room = FakeRoom::default();
    let stage = stage(&room);
    let settings = Settings {
        persona: "p1".into(),
        ..all()
    };
    let venue = stage
        .on(&client, Some(90001), &settings, Some(fake_credentials()))
        .unwrap();
    assert_eq!(
        (venue.id.as_str(), venue.session.as_str()),
        ("live:90001", "s1")
    );
    assert_eq!(
        steps(&core),
        [
            "venue.session",
            "session.note",
            "session.configure",
            "session.configure",
            "session.set_meta",
            "bus.call:scene:true",
            "bus.call:status",
            "venue.plugins"
        ]
    );
    let got = calls(&core);
    // 沙盒默认关（施工 LV-41 己）：默认的配置开播时交的是 `false`。
    assert_eq!(
        got[0].1,
        json!({"venue": "live:90001", "kind": "group", "images": false, "sandbox": false,
               "titles": false, "persona": "p1"})
    );
    assert_eq!(got[1].1["facts"][0]["kind"], "live");
    assert_eq!(got[1].1["facts"][0]["text"], crate::words::INTRO);
    // 没选对话模型的跟随默认（施工 LV-65）。
    assert_eq!(got[2].1, json!({"session": "s1", "model": null}));
    // 新造的会话设一次上下文上限（施工 LV-74）。
    assert_eq!(got[3].1, json!({"session": "s1", "context": 105_000}));
    assert_eq!(got[4].1["title"], "Live room 90001");
    assert_eq!(
        got[5].1["params"],
        json!({"on": true, "venue": "live:90001", "session": "s1", "owner": "live:owner",
               "notify": "stage", "plain_after_ms": 0, "look": true})
    );
    assert_eq!(
        got[7].1,
        json!({"venue": "live:90001", "on": ["voice-assistant-silent"]})
    );
    assert_eq!(*room.opened.lock().unwrap(), [(90001, true)]);
    room.send(chat(1001, "样本观众甲", "主播好", false));
    // 假核心收到 `write` 的时候记行的那一头还没记数：等记数。
    wait_for(|| stage.snapshot().is_some_and(|now| now.tally.written == 1));
    assert_eq!(steps(&core).len(), 10);
    assert_eq!(steps(&core)[8..], ["session.send", "bus.call:write"]);
    assert_eq!(stage.off(&client).unwrap().room, 90001);
    assert_eq!(steps(&core).last().unwrap(), "bus.call:scene:false");
    let closed = calls(&core).last().unwrap().1.clone();
    assert_eq!(
        closed["params"],
        json!({"on": false, "venue": "live:90001", "session": "s1", "owner": "live:owner"})
    );
    let before = steps(&core).len();
    room.send(chat(1001, "样本观众甲", "关了以后", false));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(steps(&core).len(), before);
    assert!(stage.snapshot().is_none());
    assert!(stage.off(&client).is_none());
}

/// 第 0 步：没有直播间号，什么都不调。
#[test]
fn no_room_number_calls_nothing() {
    let (core, client) = rig();
    let room = FakeRoom::default();
    let got = stage(&room).on(&client, None, &Settings::default(), None);
    assert_eq!(got.unwrap_err(), OnError::NoRoom);
    assert!(steps(&core).is_empty());
}

/// 第 1 步不成：停在那里。找回的旧会话不再记说明。
#[test]
fn a_refused_session_stops_there() {
    let (core, client) = rig();
    refuse(&core, "venue.session", "unknown_persona");
    let room = FakeRoom::default();
    let got = stage(&room).on(&client, Some(1), &Settings::default(), None);
    assert!(
        matches!(got, Err(OnError::Refused(Refused::Core { ref code, .. })) if code == "unknown_persona")
    );
    assert_eq!(steps(&core), ["venue.session"]);
    let (core, client) = rig();
    core.answer("venue.session", |_| {
        Ok(json!({"session": "s9", "created": false}))
    });
    let venue = stage(&room)
        .on(&client, Some(1), &Settings::default(), None)
        .unwrap();
    assert_eq!(venue.session, "s9");
    assert_eq!(steps(&core)[0..2], ["venue.session", "bus.call:scene:true"]);
}

/// 第 2 步不成：引擎没装（`no_provider`）、被别的包占着（`busy`，经总线转来在 `data.code`）、引擎还没起来
/// （`not_ready`）；会话留着，没有别的要收。
#[test]
fn a_refused_scene_leaves_nothing_behind() {
    for (data, want) in [
        (
            json!({"reason": "no_provider", "name": "conversation"}),
            Refused::NoEngine,
        ),
        (
            json!({"reason": "method_failed", "code": "busy"}),
            Refused::Busy,
        ),
        (
            json!({"reason": "method_failed", "code": "not_ready"}),
            Refused::NoEngine,
        ),
    ] {
        let (core, client) = rig();
        core.answer("bus.call", move |_| {
            Err(json!({"code": -32010, "message": "no", "data": data.clone()}))
        });
        let room = FakeRoom::default();
        let got = stage(&room).on(&client, Some(1), &Settings::default(), None);
        assert_eq!(got.unwrap_err(), OnError::Refused(want));
        assert_eq!(
            steps(&core),
            [
                "venue.session",
                "session.note",
                "session.configure",
                "session.configure",
                "session.set_meta",
                "bus.call:scene:true"
            ]
        );
        assert!(room.opened.lock().unwrap().is_empty());
    }
}

/// 第 3 步不成：关掉已经交了的场景。第 4 步不成：同样。
#[test]
fn later_failures_close_the_scene() {
    let (core, client) = rig();
    refuse(&core, "venue.plugins", "bad_params");
    let room = FakeRoom::default();
    let got = stage(&room).on(&client, Some(1), &Settings::default(), None);
    assert!(matches!(got, Err(OnError::Refused(Refused::Core { .. }))));
    assert_eq!(steps(&core).last().unwrap(), "bus.call:scene:false");
    assert!(room.opened.lock().unwrap().is_empty());
    let (core, client) = rig();
    *room.fail.lock().unwrap() = Some("no such room".into());
    let stage = stage(&room);
    let got = stage.on(&client, Some(1), &Settings::default(), None);
    assert_eq!(got.unwrap_err(), OnError::Connect("no such room".into()));
    assert_eq!(
        steps(&core),
        [
            "venue.session",
            "session.note",
            "session.configure",
            "session.configure",
            "session.set_meta",
            "bus.call:scene:true",
            "bus.call:status",
            "venue.plugins",
            "bus.call:scene:false"
        ]
    );
    assert!(stage.snapshot().is_none());
}

/// 同一个直播间再 `on` 什么都不做；换一个直播间先关掉原来的。
#[test]
fn on_again_and_switching_rooms() {
    let (core, client) = rig();
    let room = FakeRoom::default();
    let stage = stage(&room);
    let settings = Settings {
        room: Some(7),
        ..Settings::default()
    };
    stage.on(&client, None, &settings, None).unwrap();
    let before = steps(&core).len();
    stage.on(&client, Some(7), &settings, None).unwrap();
    assert_eq!(steps(&core).len(), before);
    stage.on(&client, Some(8), &settings, None).unwrap();
    assert_eq!(steps(&core)[before], "bus.call:scene:false");
    assert_eq!(*room.opened.lock().unwrap(), [(7, false), (8, false)]);
    assert_eq!(stage.snapshot().unwrap().venue.room, 8);
    stage.off(&client);
}

/// 记行慢（`session.send` 卡着）的时候，事件照样进筛子：卡着的期间放进去的 50 条都被筛子数到了。
#[test]
fn a_slow_core_does_not_hold_up_the_sieve() {
    let (core, client) = rig();
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let held = Arc::clone(&gate);
    let entered = Arc::new(AtomicBool::new(false));
    let inside = Arc::clone(&entered);
    core.answer("session.send", move |_| {
        inside.store(true, Ordering::SeqCst);
        let (open, wake) = &*held;
        let open = open.lock().unwrap();
        let _ = wake.wait_timeout_while(open, Duration::from_secs(5), |open| !*open);
        Ok(json!({"events": [10]}))
    });
    let room = FakeRoom::default();
    let stage = stage(&room);
    stage.on(&client, Some(1), &all(), None).unwrap();
    room.send(chat(1001, "样本观众甲", "第一条", false));
    wait_for(|| entered.load(Ordering::SeqCst));
    for n in 0..50 {
        room.send(chat(
            2000 + n,
            "样本观众",
            &format!("第{n}条不一样的话"),
            false,
        ));
    }
    wait_for(|| stage.snapshot().unwrap().watch.sieve.chats == 51);
    let (open, wake) = &*gate;
    *open.lock().unwrap() = true;
    wake.notify_all();
    wait_for(|| stage.snapshot().unwrap().tally.written >= 1);
    stage.off(&client);
}

/// 状态里看得到会话、连接、记数；凭据从来不在里面。
#[test]
fn the_snapshot_never_holds_credentials() {
    let (_core, client) = rig();
    let room = FakeRoom::default();
    let stage = stage(&room);
    stage
        .on(
            &client,
            Some(1),
            &Settings::default(),
            Some(fake_credentials()),
        )
        .unwrap();
    let text = format!("{:?}", stage.snapshot().unwrap());
    assert!(!text.contains("FAKE-"), "{text}");
    assert!(text.contains("logged_in: true"));
    stage.off(&client);
}

/// 沙盒开关两种取值都原样进 `venue.session`，新造的和找回的都带；都不自动起标题；开着的样子里记着用的是哪一种。
#[test]
fn the_sandbox_switch_goes_into_venue_session() {
    for (sandbox, created) in [(true, true), (false, true), (true, false), (false, false)] {
        let (core, client) = rig();
        core.answer("venue.session", move |_| {
            Ok(json!({"session": "s1", "created": created}))
        });
        let room = FakeRoom::default();
        let stage = stage(&room);
        let settings = Settings {
            sandbox,
            ..Settings::default()
        };
        stage.on(&client, Some(1), &settings, None).unwrap();
        let opened = calls(&core)[0].1.clone();
        assert_eq!(opened["sandbox"], sandbox, "{opened}");
        assert_eq!(opened["titles"], false, "{opened}");
        assert_eq!(stage.snapshot().unwrap().sandbox, sandbox);
        let noted = steps(&core).iter().any(|step| step == "session.note");
        assert_eq!(noted, created, "the intro is noted only in a new session");
        stage.off(&client);
    }
}

mod air;
mod banned;
mod cap;
mod lost;
mod plain;
mod reopen;
