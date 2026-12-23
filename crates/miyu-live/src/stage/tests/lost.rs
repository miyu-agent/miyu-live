//! 场景丢了自己接回去（施工 LV-67）：引擎重启过、手里没有场景了的，不用等弹幕就重交；没交着的不问；别的包手里的、引擎一时
//! 不答的、这一头自己关的都不动；重交不成的照 3 秒起翻倍再试，连接和「人手动开的」都留着。对着假的引擎、手拨的钟。

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use live_event::{Connection, Event};
use miyu_ext::{Core, FakeCore};
use serde_json::{Value, json};

use super::{FakeRoom, Settings, Stage, all};
use crate::air::{SETTLE_MS, View};
use crate::clock::ManualClock;
use crate::eventlog::EventLog;
use crate::pump::tests::chat;
use crate::testdir::TempDir;
use crate::testing::{FakeEngine, Says, calls};

const VENUE: &str = "live:90001";

struct Rig {
    core: FakeCore,
    client: Core,
    engine: FakeEngine,
    stage: Stage,
    room: FakeRoom,
    clock: ManualClock,
    dir: TempDir,
}

/// 假直播间连上先说 `says`；`venue.session` 依次交 `s1`、`s2`……。
fn rig(name: &str, says: Says) -> Rig {
    let (core, client) = crate::testing::rig();
    let opened = AtomicU64::new(0);
    core.answer("venue.session", move |_| {
        let n = opened.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(json!({"session": format!("s{n}"), "created": true}))
    });
    let engine = FakeEngine::install(&core);
    let room = FakeRoom::default();
    *room.says.lock().unwrap() = says;
    let clock = ManualClock::default();
    let dir = TempDir::new(name);
    let stage = Stage::new(
        Arc::new(room.clone()),
        Arc::new(EventLog::new(Some(dir.path()))),
        Arc::new(clock.clone()),
    );
    Rig {
        core,
        client,
        engine,
        stage,
        room,
        clock,
        dir,
    }
}

fn wait_for(label: &str, what: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !what() {
        assert!(Instant::now() < deadline, "waited 10 s for {label}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// 让记行的那一头转上几圈（它没事的时候 500 毫秒看一次）。
fn settle() {
    std::thread::sleep(Duration::from_millis(700));
}

fn settings() -> Settings {
    Settings {
        banned: vec!["甲词".into(), "乙词".into()],
        ..all()
    }
}

impl Rig {
    /// 自己连，等场景交过去。
    fn live(name: &str) -> Rig {
        let rig = rig(name, Says::Live);
        rig.stage
            .connect(&rig.client, Some(90001), &settings(), None)
            .unwrap();
        wait_for("handed over", || rig.engine.scene().is_some());
        wait_for("counted", || rig.logged("air").len() == 1);
        rig
    }

    /// 问一次，让记行的那一头做完该做的。
    fn look(&self) {
        self.stage.look(&self.client);
        settle();
    }

    fn opens(&self) -> usize {
        self.engine.opens().len()
    }

    fn connections(&self) -> usize {
        self.room.opened.lock().unwrap().len()
    }

    fn logged(&self, kind: &str) -> Vec<Value> {
        std::fs::read_to_string(self.dir.path().join(crate::eventlog::FILE))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|line| line["kind"] == kind)
            .collect()
    }
}

/// 引擎重启过，一条弹幕都没有：问一次就知道，重交一样的场景（同一个会话、同一份禁词），报插件，弹幕的连接不动。
#[test]
fn a_restarted_engine_gets_the_scene_back_without_any_chat() {
    let rig = Rig::live("lost-restart");
    rig.look();
    assert_eq!((rig.opens(), rig.engine.asked()), (1, 2), "still ours");
    rig.engine.restart();
    rig.look();
    assert_eq!(rig.engine.scene().as_deref(), Some(VENUE));
    let opens = rig.engine.opens();
    assert_eq!(opens.len(), 2);
    assert_eq!(opens[0], opens[1]);
    assert_eq!(opens[1]["banned"], json!(["甲词", "乙词"]));
    let plugins = calls(&rig.core)
        .iter()
        .filter(|(method, _)| method == "venue.plugins")
        .count();
    assert_eq!(plugins, 2);
    assert_eq!(rig.connections(), 1);
    assert_eq!(rig.stage.snapshot().unwrap().tally.rescened, 1);
    let lost = rig.logged("scene");
    assert_eq!(lost.len(), 1, "{lost:?}");
    assert_eq!(
        (&lost[0]["lost"], &lost[0]["session"]),
        (&json!(VENUE), &json!("s1"))
    );
    rig.look();
    assert_eq!(rig.opens(), 2, "handed over once");
}

/// 没交着场景的时候一次都不问：没开、没在播、关掉了。
#[test]
fn the_engine_is_not_asked_while_no_scene_is_handed_over() {
    let rig = rig("lost-idle", Says::NotLive);
    rig.look();
    assert!(calls(&rig.core).is_empty());
    rig.stage
        .connect(&rig.client, Some(90001), &settings(), None)
        .unwrap();
    wait_for("not live", || {
        rig.stage.snapshot().unwrap().air == View::Waiting
    });
    let asked = rig.engine.asked();
    rig.look();
    assert_eq!(rig.engine.asked(), asked, "waiting for the stream to start");
    rig.stage.off(&rig.client);
    rig.look();
    assert_eq!((rig.engine.asked(), rig.opens()), (asked, 0));
}

/// 场景在别的包手里：不去抢（一次都不交）；它空出来了才交。
#[test]
fn a_scene_in_other_hands_is_left_alone_until_it_is_free() {
    let rig = Rig::live("lost-other");
    rig.engine.set_scene(Some("live:other"));
    rig.look();
    rig.look();
    assert_eq!(rig.opens(), 1);
    assert_eq!(rig.engine.scene().as_deref(), Some("live:other"));
    rig.engine.set_scene(None);
    rig.look();
    assert_eq!(
        (rig.opens(), rig.engine.scene().as_deref()),
        (2, Some(VENUE))
    );
}

/// 引擎没连着、在加载模型、到时候没答、没装，和没有 `scene` 这一格的旧引擎：都不算丢，不交；等它答得了、说没有了才重交。
#[test]
fn an_engine_that_cannot_answer_has_not_lost_the_scene() {
    let rig = Rig::live("lost-away");
    rig.engine.restart();
    for data in [
        json!({"reason": "program_not_running"}),
        json!({"reason": "unregistered", "method": "conversation.status"}),
        json!({"reason": "method_failed", "code": "not_ready"}),
        json!({"reason": "method_timeout"}),
        json!({"reason": "no_provider", "name": "conversation"}),
    ] {
        rig.engine.away(Some(data));
        rig.stage.look(&rig.client);
    }
    settle();
    assert_eq!(rig.opens(), 1);
    assert!(rig.logged("scene").is_empty());
    rig.engine.away(None);
    rig.look();
    assert_eq!(
        (rig.opens(), rig.engine.scene().as_deref()),
        (2, Some(VENUE))
    );

    let rig = Rig::live("lost-old");
    rig.engine.old();
    rig.engine.restart();
    rig.look();
    assert_eq!(rig.opens(), 1);
}

/// 重交不成（引擎又没了）：3 秒、6 秒以后再试，没到时候不试；同一个原因只记一条；弹幕的连接不断，人手动开的还是人手动
/// 开的。引擎重新就绪的马上就试，不等。
#[test]
fn a_failed_return_backs_off_and_keeps_the_connection() {
    let rig = rig("lost-backoff", Says::NotLive);
    rig.stage
        .on(&rig.client, Some(90001), &settings(), None)
        .unwrap();
    rig.engine.restart();
    rig.engine
        .refuse(Some(json!({"reason": "program_not_running"})));
    rig.look();
    assert_eq!(rig.opens(), 2, "tried once");
    for (wait, tries) in [(3_000, 3), (6_000, 4), (12_000, 5)] {
        rig.clock.advance(wait - 1);
        rig.look();
        assert_eq!(rig.opens(), tries - 1, "not before {wait} ms");
        rig.clock.advance(1);
        settle();
        assert_eq!(rig.opens(), tries, "after {wait} ms");
    }
    let logged = rig.logged("scene");
    assert_eq!(logged.len(), 2, "{logged:?}");
    assert_eq!(
        (&logged[1]["why"], &logged[1]["retry_in_ms"]),
        (&json!("no_engine"), &json!(3000))
    );
    rig.engine.refuse(None);
    rig.stage.engine_back();
    wait_for("handed over again", || rig.engine.scene().is_some());
    assert_eq!(rig.opens(), 6);
    assert_eq!(rig.connections(), 1);
    assert_eq!(rig.stage.snapshot().unwrap().air, View::Forced);
}

/// 引擎手里没有场景，是因为直播会话被删了：重交时引擎说会话没有了，照被删了重开，交新的会话。
#[test]
fn a_deleted_session_is_reopened_and_handed_over() {
    let rig = Rig::live("lost-deleted");
    rig.engine.delete("s1");
    rig.engine.restart();
    rig.look();
    wait_for("handed over", || rig.engine.scene().is_some());
    let sessions: Vec<Value> = rig
        .engine
        .opens()
        .iter()
        .map(|open| open["session"].clone())
        .collect();
    assert_eq!(sessions, ["s1", "s1", "s2"]);
    assert_eq!(rig.stage.snapshot().unwrap().venue.session, "s2");
    assert_eq!(rig.connections(), 1);
}

/// 这一头自己关的不接回去：`off` 以后；下播关了场景以后；正在等下播那 10 秒的时候引擎重启了（重新开播才交）。
#[test]
fn leaving_on_purpose_is_never_undone() {
    let rig = Rig::live("lost-off");
    rig.stage.off(&rig.client);
    assert!(rig.engine.scene().is_none());
    rig.look();
    rig.stage.engine_back();
    settle();
    assert_eq!(rig.opens(), 1);

    let rig = Rig::live("lost-ended");
    rig.room.send(Event::LiveEnd);
    settle();
    rig.engine.restart();
    rig.look();
    assert_eq!(rig.opens(), 1, "the stream is ending");
    rig.clock.advance(SETTLE_MS);
    rig.look();
    assert_eq!(rig.opens(), 1);
    rig.room.send(Event::Connection(Connection::Connected {
        room_id: 90001,
        live: Some(true),
    }));
    wait_for("live again", || rig.engine.scene().is_some());
    assert_eq!(rig.opens(), 2);
}

/// 弹幕先碰上（`write` 回 `no_scene`）：当场重交一次，之后问引擎的那一次不再交。重交不成的照同一个节奏等，不是来一条弹幕
/// 试一次。
#[test]
fn chat_that_finds_no_scene_hands_over_once_and_does_not_hammer() {
    let rig = Rig::live("lost-chat");
    rig.engine.restart();
    rig.room.send(chat(1001, "样本观众甲", "今天讲什么", false));
    wait_for("handed over by the line", || rig.opens() == 2);
    wait_for("the line is written", || {
        rig.stage.snapshot().unwrap().tally.written == 1
    });
    rig.look();
    assert_eq!(rig.opens(), 2);

    rig.engine.restart();
    rig.engine
        .refuse(Some(json!({"reason": "program_not_running"})));
    for n in 2..=5 {
        rig.room.send(chat(
            1000 + n,
            "样本观众乙",
            &format!("第 {n} 个问题"),
            false,
        ));
    }
    wait_for("the lines are recorded", || {
        rig.stage.snapshot().unwrap().tally.write_failed == 4
    });
    settle();
    assert_eq!(rig.opens(), 3, "one try, then every 3 s or longer");
    rig.engine.refuse(None);
    rig.clock.advance(3_000);
    wait_for("handed over again", || rig.engine.scene().is_some());
    assert_eq!((rig.opens(), rig.connections()), (4, 1));
}
