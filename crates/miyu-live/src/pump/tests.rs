//! 弹幕的那一头：事件进筛子、到点交 `Tick`、筛出来的排进去；连接状态只进日志和状态；凭据被拒改成匿名。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use live_event::{Chat, Connection, Disconnect, Event, Gift, User, Yuan};
use live_sieve::{Config, Sieve};

use super::{Link, Pump, Watch};
use crate::clock::{ManualClock, SystemClock};
use crate::desk::Inbox;
use crate::eventlog::EventLog;
use crate::lines::Kind;
use crate::source::Opener;
use crate::testdir::TempDir;
use crate::testing::FakeRoom;

pub fn chat(id: u64, name: &str, text: &str, streamer: bool) -> Event {
    Event::Chat(Chat {
        user: User::new(id, name.into()),
        text: text.into(),
        emoticon: false,
        badge: None,
        member: None,
        is_streamer: streamer,
        is_moderator: false,
        time_ms: 0,
    })
}

pub fn gift(id: u64, name: &str, yuan: u64) -> Event {
    Event::Gift(Gift {
        user: User::new(id, name.into()),
        name: "小花花".into(),
        count: 1,
        total: Yuan::from_yuan(yuan),
        paid: true,
        combo_id: None,
    })
}

struct Rig {
    pump: Pump,
    inbox: Arc<Inbox>,
    watch: Arc<Mutex<Watch>>,
    room: FakeRoom,
    _dir: TempDir,
    log: std::path::PathBuf,
}

fn rig(name: &str, banned: &[&str]) -> Rig {
    let dir = TempDir::new(name);
    let room = FakeRoom::default();
    let source = room
        .open(90001, Some(crate::testing::fake_credentials()))
        .unwrap();
    let inbox = Arc::new(Inbox::default());
    let watch = Arc::new(Mutex::new(Watch {
        logged_in: true,
        ..Watch::default()
    }));
    let log = Arc::new(EventLog::new(Some(dir.path())));
    let config = Config {
        banned: banned.iter().map(ToString::to_string).collect(),
        names: vec!["小助手".into()],
        ..Config::default()
    };
    let pump = Pump::new(
        90001,
        source,
        Arc::new(room.clone()),
        Sieve::new(config),
        Arc::clone(&inbox),
        log,
        Arc::new(ManualClock::default()),
        Arc::clone(&watch),
    );
    Rig {
        pump,
        inbox,
        watch,
        room,
        log: dir.path().join(crate::eventlog::FILE),
        _dir: dir,
    }
}

fn drain(inbox: &Inbox) -> Vec<crate::lines::Entry> {
    inbox.take_all()
}

/// 三条弹幕、一条主播的、一条叫了名字的马上出；到了门槛的礼物等合并窗口到点才出，名字在 `words` 里。
#[test]
fn events_go_through_the_sieve_into_the_inbox() {
    let mut rig = rig("pump-lines", &[]);
    rig.pump
        .event(1_000, chat(1001, "样本观众甲", "主播好", false));
    rig.pump
        .event(1_100, chat(1002, "样本观众乙", "今天唱什么？", false));
    rig.pump
        .event(1_200, chat(2001, "样本主播", "开始了", true));
    rig.pump
        .event(1_300, chat(1003, "样本观众丙", "小助手在吗", false));
    rig.pump.event(1_400, gift(1004, "样本观众丁", 5));
    // 礼物的合并窗口 3 秒（施工 LV-48 乙）：1.4 秒进来，4.4 秒才出。
    rig.pump.due(4_000);
    assert_eq!(rig.inbox.queued(), 4, "the gift waits for its window");
    rig.pump.due(4_400);
    let got = drain(&rig.inbox);
    let short: Vec<(&str, &str, Kind)> = got
        .iter()
        .map(|entry| (entry.external.as_str(), entry.text.as_str(), entry.kind))
        .collect();
    assert_eq!(
        short,
        [
            ("live:u1001", "主播好", Kind::Plain),
            ("live:u1002", "今天唱什么？", Kind::Plain),
            ("live:owner", "开始了", Kind::Plain),
            ("live:u1003", "小助手在吗", Kind::Named),
            ("live:u1004", "(gift: 小花花 x1, 5 yuan)", Kind::Paid),
        ]
    );
    assert_eq!(got[4].words, ["样本观众丁"]);
    assert_eq!(rig.watch.lock().unwrap().sieve.chats, 4);
}

/// 连接的状态不进会话，只进日志和状态；禁词丢掉的进日志。
#[test]
fn connection_states_and_drops_go_to_the_log_only() {
    let mut rig = rig("pump-log", &["坏词"]);
    rig.pump.event(
        0,
        Event::Connection(Connection::Connected {
            room_id: 90001,
            live: None,
        }),
    );
    assert_eq!(rig.watch.lock().unwrap().link, Link::Connected);
    rig.pump.event(
        10,
        Event::Connection(Connection::Disconnected {
            reason: Disconnect::Network("closed by server".into()),
            retry_in_ms: 2_000,
        }),
    );
    assert!(matches!(
        rig.watch.lock().unwrap().link,
        Link::Retrying {
            retry_in_ms: 2_000,
            ..
        }
    ));
    rig.pump
        .event(20, chat(1001, "样本观众甲", "有坏词", false));
    assert!(drain(&rig.inbox).is_empty());
    let log = std::fs::read_to_string(&rig.log).unwrap();
    assert!(log.contains("\"state\":\"connected\""));
    assert!(log.contains("\"state\":\"disconnected\""));
    assert!(log.contains("\"reason\":\"banned\""));
    assert_eq!(
        rig.room.opened.lock().unwrap().len(),
        1,
        "no reconnect for a plain drop"
    );
}

/// 认证被拒（凭据失效）：状态里写明，丢掉凭据照匿名重新连。
#[test]
fn rejected_credentials_reconnect_anonymously() {
    let mut rig = rig("pump-auth", &[]);
    rig.pump.event(
        0,
        Event::Connection(Connection::Disconnected {
            reason: Disconnect::AuthRejected("auth reply code -101".into()),
            retry_in_ms: 1_000,
        }),
    );
    assert_eq!(
        *rig.room.opened.lock().unwrap(),
        [(90001, true), (90001, false)]
    );
    let watch = rig.watch.lock().unwrap().clone();
    assert!(watch.rejected && !watch.logged_in);
    rig.room.send(chat(1001, "样本观众甲", "新连接上的", false));
    let event = rig.pump.source.recv(Duration::from_secs(5)).unwrap();
    assert!(matches!(event, Event::Chat(chat) if chat.text == "新连接上的"));
}

/// 真的线程：放进去的事件出来；叫停以后很快结束。
#[test]
fn the_thread_runs_until_stopped() {
    let dir = TempDir::new("pump-thread");
    let room = FakeRoom::default();
    let source = room.open(90001, None).unwrap();
    let inbox = Arc::new(Inbox::default());
    let pump = Pump::new(
        90001,
        source,
        Arc::new(room.clone()),
        Sieve::new(Config::default()),
        Arc::clone(&inbox),
        Arc::new(EventLog::new(Some(dir.path()))),
        Arc::new(SystemClock::default()),
        Arc::new(Mutex::new(Watch::default())),
    );
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let thread = std::thread::spawn(move || pump.run(&flag));
    room.send(chat(1001, "样本观众甲", "你好", false));
    let got = inbox.pop().unwrap();
    assert_eq!(got.text, "你好");
    let began = Instant::now();
    stop.store(true, Ordering::SeqCst);
    thread.join().unwrap();
    assert!(began.elapsed() < Duration::from_secs(2));
}

/// 流量：连接交来的事件各数一格；`on` 以后每到一分钟往日志里记一条（晚叫了只记一条），内容和 `status` 一样。
#[test]
fn traffic_is_counted_and_logged_every_minute() {
    let mut rig = rig("pump-traffic", &[]);
    rig.pump.event(0, chat(1001, "样本观众甲", "你好", false));
    rig.pump
        .event(10, Event::Enter(User::new(1002, "样本观众乙".into())));
    rig.pump.event(20, gift(1003, "样本观众丙", 5));
    let watch = rig.watch.lock().unwrap().clone();
    assert_eq!(
        (
            watch.incoming.chats,
            watch.incoming.enters,
            watch.incoming.gifts
        ),
        (1, 1, 1)
    );
    let traffic = || {
        std::fs::read_to_string(&rig.log)
            .unwrap_or_default()
            .lines()
            .filter(|line| line.contains("\"kind\":\"traffic\""))
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .collect::<Vec<_>>()
    };
    rig.pump.due(59_999);
    assert!(traffic().is_empty());
    rig.pump.due(60_000);
    assert_eq!(traffic().len(), 1);
    let first = &traffic()[0];
    assert_eq!(first["in"]["chats"], 1);
    assert_eq!(first["in"]["enters"], 1);
    assert_eq!(first["lines"]["plain"], 1);
    assert_eq!(
        first["lines"]["paid"], 1,
        "the gift's window closed before the minute"
    );
    rig.pump.due(200_000);
    rig.pump.due(200_001);
    assert_eq!(traffic().len(), 2, "a late call writes one record");
    rig.pump.due(260_000);
    assert_eq!(traffic().len(), 3);
}

mod budget;
