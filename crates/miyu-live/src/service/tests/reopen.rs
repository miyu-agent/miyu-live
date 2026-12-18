//! 直播会话被删了自己重开，和自己开、`off` 用的是同一把先后的锁（施工 LV-48 丁）：重开被拒时关掉并照自己开的那一套排
//! 重试（`status` 说还没连上、30 秒后再试，时间不到不再开）；重开的时候来了 `off`，最后是关着、停住；重开的时候自己开
//! 也来问，不会再开一遍；重开以后 `status` 的会话编号是新的。能扣住回答的假核心把重开卡在第二次 `venue.session` 上。

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use miyu_ext::{Core, Extension};
use serde_json::{Map, Value, json};

use super::Service;
use crate::clock::ManualClock;
use crate::pump::tests::chat;
use crate::testdir::TempDir;
use crate::testing::{FakePassport, FakeRoom, FakeVault, HeldCore, Hold};

struct Rig {
    core: HeldCore,
    service: Arc<Service>,
    client: Core,
    room: FakeRoom,
    clock: ManualClock,
    hold: Arc<Hold>,
    gone: Arc<Mutex<HashSet<String>>>,
    _dir: TempDir,
}

/// 设置里有房间号、都接；第二次以后的 `venue.session`：`refuse` 的一律拒，不拒的扣住（等测试放开）再交 `s2`。
fn rig(name: &str, refuse: bool) -> Rig {
    let dir = TempDir::new(name);
    let room = FakeRoom::default();
    let clock = ManualClock::default();
    let service = Service::new(
        Some(dir.path()),
        Arc::new(room.clone()),
        Arc::new(FakePassport::default()),
        Arc::new(FakeVault::default()),
        Arc::new(clock.clone()),
        true,
    );
    let mut ext = Extension::new("t", "0");
    service.handlers(&mut ext);
    let mut config = Map::new();
    config.insert("live.room".into(), json!("90001"));
    config.insert("live.reply.judge".into(), json!("all"));
    let (core, client) = HeldCore::start(ext, &config);
    let hold = Arc::new(Hold::default());
    let gone: Arc<Mutex<HashSet<String>>> = Arc::default();
    let opened = AtomicU64::new(0);
    let refusing = AtomicBool::new(refuse);
    let gate = Arc::clone(&hold);
    core.answer("venue.session", move |_| {
        let n = opened.fetch_add(1, Ordering::SeqCst) + 1;
        if n > 1 {
            if refusing.load(Ordering::SeqCst) {
                return Err(json!({"code": -32010, "message": "no", "data": {"reason": "denied"}}));
            }
            gate.wait("open", Duration::from_secs(8));
        }
        Ok(json!({"session": format!("s{n}"), "created": true}))
    });
    core.answer("session.note", |_| Ok(json!({"events": [1]})));
    core.answer("session.set_meta", |_| Ok(json!({})));
    core.answer("venue.plugins", |_| Ok(json!({})));
    let seq = AtomicU64::new(10);
    let deleted = Arc::clone(&gone);
    core.answer("session.send", move |params| {
        let session = params["session"].as_str().unwrap_or_default();
        if deleted.lock().unwrap().contains(session) {
            return Err(json!({"code": -32010, "message": "会话不存在。",
                              "data": {"reason": "session_not_found"}}));
        }
        Ok(json!({"events": [seq.fetch_add(1, Ordering::SeqCst)]}))
    });
    core.answer("bus.call", |params| match params["method"].as_str() {
        Some("status") => Ok(json!({"plain_after_ms": 0})),
        _ => Ok(json!({"plugins": [], "names": []})),
    });
    Rig {
        core,
        service,
        client,
        room,
        clock,
        hold,
        gone,
        _dir: dir,
    }
}

fn wait_for(label: &str, what: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !what() {
        assert!(Instant::now() < deadline, "waited 5 s for {label}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

impl Rig {
    /// 调方法；`on` 带 `now`（施工 LV-64 复核：不带的照在不在播算，这里的假直播间什么都不说）。
    fn method(&self, name: &str) -> Value {
        let params = if name == "on" {
            json!({"now": true})
        } else {
            json!({})
        };
        self.core.request(
            "method.call",
            &json!({"method": name, "language": "zh", "params": params}),
        )
    }

    fn sent(&self, method: &str) -> Vec<Value> {
        self.core
            .calls()
            .into_iter()
            .filter(|(name, _)| name == method)
            .map(|(_, params)| params)
            .collect()
    }

    /// 交场景（开、关）：开没开、会话。
    fn scenes(&self) -> Vec<(bool, Value)> {
        self.sent("bus.call")
            .into_iter()
            .filter(|params| params["method"] == "scene")
            .map(|params| {
                (
                    params["params"]["on"] == true,
                    params["params"]["session"].clone(),
                )
            })
            .collect()
    }

    /// 开着、会话 `s1`；然后把它删掉，来一条弹幕（`session.send` 回会话没有了，开始重开）。
    fn delete_and_chat(&self) {
        assert_eq!(self.method("on")["session"], "s1");
        self.gone.lock().unwrap().insert("s1".into());
        self.room.send(chat(1001, "样本观众甲", "主播好", false));
    }
}

/// 重开被拒：关掉，照自己开的那一套排重试（`status` 说还没连上、原因、30 秒后再试）；时间不到问几次都不再开。
#[test]
fn a_refused_reopen_is_retried_by_the_auto_rules() {
    let rig = rig("svc-reopen-refused", true);
    rig.delete_and_chat();
    wait_for("retrying", || rig.method("status")["why"] == "refused");
    let status = rig.method("status");
    assert_eq!(
        (&status["on"], &status["auto"], &status["retry_in_ms"]),
        (&json!(false), &json!("retrying"), &json!(30000))
    );
    let first = status["text"][0].as_str().unwrap_or_default().to_string();
    assert!(
        first.starts_with("直播：还没连上（") && first.ends_with("30 秒后再试"),
        "{first}"
    );
    for _ in 0..3 {
        rig.clock.advance(5_000);
        rig.service.tick(&rig.client);
    }
    assert_eq!(rig.sent("venue.session").len(), 2, "no spinning");
}

/// 重开卡在第二次 `venue.session` 上时来了 `off`：`off` 等它开完再关；最后是关着、停住，时间往后走也不再开。
#[test]
fn off_during_a_reopen_ends_off() {
    let rig = rig("svc-reopen-off", false);
    rig.delete_and_chat();
    rig.hold.wait_inside(1, Duration::from_secs(5));
    let off = std::thread::scope(|scope| {
        let off = scope.spawn(|| rig.method("off"));
        wait_for("off has paused", || rig.service.keep.paused());
        std::thread::sleep(Duration::from_millis(100));
        assert!(!off.is_finished(), "off waits for the reopen");
        rig.hold.release_all();
        off.join().unwrap()
    });
    assert_eq!(off["off"], true, "{off}");
    let status = rig.method("status");
    assert_eq!(
        (&status["on"], &status["auto"]),
        (&json!(false), &json!("paused"))
    );
    assert_eq!(
        rig.scenes(),
        [
            (true, json!("s1")),
            (true, json!("s2")),
            (false, json!("s2"))
        ]
    );
    for _ in 0..3 {
        rig.clock.advance(60_000);
        rig.service.tick(&rig.client);
    }
    assert_eq!(rig.sent("venue.session").len(), 2);
}

/// 重开卡住的时候自己开也来问一次：它等重开做完，看到已经开着同一个直播间，什么都不做；`venue.session` 一共两次，
/// 场景只开了 `s1`、`s2` 两次；那一条弹幕在 `s2` 里记了；`status` 的会话编号是 `s2`。
#[test]
fn the_auto_check_does_not_open_twice_during_a_reopen() {
    let rig = rig("svc-reopen-auto", false);
    rig.delete_and_chat();
    rig.hold.wait_inside(1, Duration::from_secs(5));
    std::thread::scope(|scope| {
        let tick = scope.spawn(|| rig.service.tick(&rig.client));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!tick.is_finished(), "the auto check waits for the reopen");
        rig.hold.release_all();
        tick.join().unwrap();
    });
    wait_for("recorded again", || rig.sent("session.send").len() == 2);
    assert_eq!(rig.sent("session.send")[1]["session"], "s2");
    assert_eq!(rig.sent("venue.session").len(), 2);
    assert_eq!(rig.scenes(), [(true, json!("s1")), (true, json!("s2"))]);
    let status = rig.method("status");
    assert_eq!(
        (&status["on"], &status["session"]),
        (&json!(true), &json!("s2"))
    );
    rig.method("off");
}
