//! 流量：每一种事件数到自己那一格；记录和 `status` 的那几行照筛子自己的记数。

use live_event::{Connection, CountKind, Event, MemberTier, Membership, SuperChat, User, Yuan};
use live_sieve::Stats;
use serde_json::json;

use super::{Incoming, Replies, lines};
use crate::pump::Watch;
use crate::pump::tests::{chat, gift};
use crate::reply::Judge;

#[test]
fn each_kind_of_event_is_counted() {
    let user = || User::new(1001, "样本观众甲".into());
    let mut incoming = Incoming::default();
    for event in [
        chat(1001, "样本观众甲", "你好", false),
        chat(1002, "样本观众乙", "你好", false),
        gift(1003, "样本观众丙", 1),
        Event::SuperChat(SuperChat {
            user: user(),
            text: "加油".into(),
            price: Yuan::from_yuan(30),
            id: 1,
        }),
        Event::Membership(Membership {
            user: user(),
            tier: MemberTier::Captain,
            months: 1,
            price: Yuan::from_yuan(138),
        }),
        Event::Enter(user()),
        Event::Enter(user()),
        Event::Enter(user()),
        Event::Follow(user()),
        Event::Share(user()),
        Event::LiveStart,
        Event::Count {
            kind: CountKind::Watched,
            value: 9,
        },
        Event::Connection(Connection::Connected {
            room_id: 1,
            live: None,
        }),
    ] {
        incoming.count(&event);
    }
    assert_eq!(
        incoming,
        Incoming {
            chats: 2,
            gifts: 1,
            super_chats: 1,
            memberships: 1,
            enters: 3,
            follows: 1,
            shares: 1,
            other: 3,
        }
    );
}

#[test]
fn the_record_and_the_status_lines_read_the_sieve_stats() {
    let incoming = Incoming {
        chats: 12,
        gifts: 2,
        enters: 40,
        ..Incoming::default()
    };
    let sieve = Stats {
        out_paid: 1,
        out_named: 2,
        out_plain: 3,
        out_echo: 4,
        out_small_gifts: 5,
        banned: 6,
        emoticon: 7,
        empty: 8,
        echo: 9,
        pool_full: 10,
        pool_expired: 11,
        ..Stats::default()
    };
    let watch = Watch {
        incoming,
        sieve,
        withheld: 3,
        engine_late: 4,
        replies: Replies {
            judged: 5,
            accepted: 2,
            late: 3,
            busy: 7,
        },
        off_air: 13,
        ..Watch::default()
    };
    assert_eq!(
        super::json(&watch),
        json!({
            "in": {"chats": 12, "gifts": 2, "super_chats": 0, "memberships": 0, "enters": 40,
                   "follows": 0, "shares": 0, "other": 0},
            "lines": {"paid": 1, "named": 2, "plain": 3},
            "digests": {"echo": 4, "small_gifts": 5},
            "dropped": {"banned": 6, "emoticon": 7, "empty": 8, "echo": 9, "pool_full": 10, "pool_expired": 11},
            "withheld": 3,
            "engine_late": 4,
            "judged": 5,
            "accepted": 2,
            "late": 3,
            "busy": 7,
            "off_air": 13,
        })
    );
    assert_eq!(
        lines("zh", &watch, Judge::Model),
        [
            "连接交来：弹幕 12、礼物 2、醒目留言 0、上舰 0、进场 40、关注 0、分享 0、别的 0",
            "给 AI 看的行：付费 1、点名 2、普通 3；摘要：刷屏 4、小礼物 5；没念的句子 3；等太久没轮到回答的 4 条",
            "筛子丢掉：禁词 6、表情 7、空的 8、刷屏合并 9、候选池满 10、等太久 11",
            "判断 5 次，其中要接 2 次；等判断太久没用上 3 条；引擎排满没交出去 7 条",
        ]
    );
    // 都接的不问判官，不说判断那半句（施工 LV-35 戊）。
    assert_eq!(
        lines("zh", &watch, Judge::All).last().unwrap(),
        "引擎排满没交出去 7 条"
    );
    for language in ["en", "ja"] {
        for judge in [Judge::Model, Judge::All] {
            let last = lines(language, &watch, judge).pop().unwrap();
            assert!(last.contains('7') && !last.contains('{'), "{last}");
            assert_eq!(last.contains('5'), judge == Judge::Model, "{last}");
        }
        // 没念的（3）后面是等太久没轮到回答的（施工 LV-71）：两个数分开。
        let out = &lines(language, &watch, Judge::Model)[1];
        let numbers: Vec<&str> = out
            .split(|c: char| !c.is_ascii_digit())
            .filter(|n| !n.is_empty())
            .collect();
        assert_eq!(numbers, ["1", "2", "3", "4", "5", "3", "4"], "{out}");
    }
}
