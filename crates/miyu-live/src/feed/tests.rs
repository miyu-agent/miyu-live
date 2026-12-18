//! 回放的文件：头一行的房间和主播、时刻差、只认业务报文；回放照时刻、能叫停。

use std::time::{Duration, Instant};

use live_bili::{Connection, Event};

use super::{ReplayOpener, parse};
use crate::source::Opener;
use crate::testdir::TempDir;

/// 一条弹幕的报文（同 `live-bili` 的写法），名字、编号都是编的。
pub fn danmu(t: u64, uid: u64, name: &str, text: &str) -> String {
    let body = serde_json::json!({"cmd": "DANMU_MSG", "info": [
        [0, 1, 25, 0, t, 0, 0, "", 0, 0, 0, "", 0, "{}", "{}", {}],
        text, [uid, name, 0], [], [], [], 0, 0]});
    serde_json::json!({"t": t, "op": 5, "body": body}).to_string()
}

const HEAD: &str = r#"{"room_id": 90001, "streamer": 2001}"#;

/// 头一行的 `live`（施工 LV-64）：写了的交在「连上了」里，不写、不是真假的是读不到。
#[test]
fn the_head_line_may_say_whether_the_room_is_live() {
    for (head, want) in [
        (r#"{"room_id": 90001, "live": false}"#, Some(false)),
        (r#"{"room_id": 90001, "live": true}"#, Some(true)),
        (r#"{"room_id": 90001, "live": 1}"#, None),
        (HEAD, None),
    ] {
        let events = parse(head, 12).unwrap();
        assert_eq!(
            events,
            [(
                0,
                Event::Connection(Connection::Connected {
                    room_id: 90001,
                    live: want
                })
            )],
            "{head}"
        );
    }
}

#[test]
fn the_head_line_sets_room_and_streamer_and_times_are_relative() {
    let text = [
        HEAD.to_string(),
        danmu(1_700_000_001_000, 1001, "样本观众甲", "你好"),
        r#"{"t": 1700000001500, "op": 3, "body": 1}"#.to_string(),
        String::new(),
        danmu(1_700_000_003_000, 2001, "样本主播", "开始了"),
    ]
    .join("\n");
    let events = parse(&text, 12).unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(
        events[0],
        (
            0,
            Event::Connection(Connection::Connected {
                room_id: 90001,
                live: None
            })
        )
    );
    let Event::Chat(first) = &events[1].1 else {
        panic!("{:?}", events[1]);
    };
    assert_eq!(
        (events[1].0, first.text.as_str(), first.is_streamer),
        (0, "你好", false)
    );
    let Event::Chat(owner) = &events[2].1 else {
        panic!("{:?}", events[2]);
    };
    assert_eq!((events[2].0, owner.is_streamer), (2_000, true));
    assert!(parse("not json", 1).unwrap_err().starts_with("line 1"));
    let plain = parse(&danmu(5, 2001, "样本主播", "嗯"), 77).unwrap();
    assert_eq!(
        plain[0].1,
        Event::Connection(Connection::Connected {
            room_id: 77,
            live: None
        })
    );
    let Event::Chat(nobody) = &plain[1].1 else {
        panic!()
    };
    assert!(
        !nobody.is_streamer,
        "without the head line nobody is the streamer"
    );
}

/// 加快 100 倍：2 秒的间隔 20 毫秒就到；丢掉回放就停。
#[test]
fn replay_follows_the_times_and_stops_when_dropped() {
    let dir = TempDir::new("feed-replay");
    let path = dir.path().join("feed.jsonl");
    let text = [
        HEAD.to_string(),
        danmu(1_000, 1001, "样本观众甲", "一"),
        danmu(3_000, 1002, "样本观众乙", "二"),
        danmu(600_000, 1003, "样本观众丙", "很久以后"),
    ]
    .join("\n");
    std::fs::write(&path, text).unwrap();
    let opener = ReplayOpener {
        path: path.clone(),
        speed: 100.0,
    };
    let began = Instant::now();
    let mut source = opener.open(90001, None).unwrap();
    let mut got = Vec::new();
    while got.len() < 3 {
        if let Some(event) = source.recv(Duration::from_secs(5)) {
            got.push(event);
        } else {
            break;
        }
    }
    assert_eq!(got.len(), 3);
    assert!(began.elapsed() >= Duration::from_millis(20));
    assert!(!source.finished());
    drop(source);
    let missing = ReplayOpener {
        path: dir.path().join("none.jsonl"),
        speed: 1.0,
    };
    assert!(missing.open(1, None).is_err());
}

/// 端到端用的假直播间（`tools/e2e/feed/basic.jsonl`）读得出：连上时没在播、开播以前的一条、开播（施工 LV-64），三条弹幕、
/// 一份 5 元的礼物、主播的一条、关掉以后的一条。
#[test]
fn the_end_to_end_feed_parses() {
    let text = include_str!("../../../../tools/e2e/feed/basic.jsonl");
    let events = parse(text, 1).unwrap();
    let short: Vec<String> = events
        .iter()
        .map(|(at, event)| match event {
            Event::Chat(chat) => {
                format!("{at} {} {} {}", chat.user.id, chat.text, chat.is_streamer)
            }
            Event::Gift(gift) => format!(
                "{at} gift {} {} {}",
                gift.user.name, gift.count, gift.total.milli
            ),
            other => format!("{at} {other:?}"),
        })
        .collect();
    assert_eq!(
        short,
        [
            "0 Connection(Connected { room_id: 90001, live: Some(false) })",
            "0 Count { kind: OnlineRank, value: 3 }",
            "5000 1006 开播以前的弹幕 false",
            "10000 LiveStart",
            "20000 1001 主播晚上好 false",
            "22000 1002 今天播什么呀？ false",
            "24000 1003 来了来了 false",
            "30000 gift 样本观众丁 5 5000",
            "40000 2001 欢迎大家来玩 true",
            "150000 1005 关掉以后来的弹幕 false",
        ]
    );
}
