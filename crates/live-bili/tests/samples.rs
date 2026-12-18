//! 用录下来的真实报文（换过昵称、编号、头像）和手写的样本测解析。不联网。
//!
//! `tests/data/messages.jsonl`：从直播间 5050 匿名录的 10 分钟里挑的，昵称、用户编号、头像地址、弹幕内容都换成了编的。
//! `tests/data/synthetic.jsonl`：录音里没有出现的种类，照原型和公开资料手写，不是真实样本。

// 测试文件：同 clippy.toml 的 allow-unwrap-in-tests，读样本的小函数里也照样 unwrap。
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use live_bili::{CountKind, Event, MemberTier, Parsed, RoomContext, User, Yuan, parse_message};
use serde_json::Value;

const CTX: RoomContext = RoomContext {
    room_id: 5050,
    streamer: 2001,
};

fn lines(name: &str) -> Vec<(Value, String)> {
    let path = format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|l| (serde_json::from_str(l).unwrap(), l.to_string()))
        .collect()
}

fn one(raw: &str) -> Event {
    match parse_message(raw.as_bytes(), &CTX).1 {
        Parsed::Events(mut e) if e.len() == 1 => e.remove(0),
        other => panic!("{other:?} <- {raw}"),
    }
}

fn users(e: &Event) -> Option<&User> {
    match e {
        Event::Chat(c) => Some(&c.user),
        Event::Gift(g) => Some(&g.user),
        Event::SuperChat(s) => Some(&s.user),
        Event::Membership(m) => Some(&m.user),
        Event::Enter(u) | Event::Follow(u) | Event::Share(u) => Some(u),
        _ => None,
    }
}

#[test]
fn recorded_messages_parse_as_expected() {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for (v, raw) in lines("messages.jsonl") {
        let cmd = v["cmd"].as_str().unwrap().to_string();
        *seen.entry(cmd.clone()).or_default() += 1;
        match cmd.as_str() {
            "DANMU_MSG" => {
                let Event::Chat(c) = one(&raw) else { panic!() };
                let info = &v["info"];
                assert_eq!(c.text, info[1].as_str().unwrap());
                assert_eq!(c.emoticon, info[0][12] == 1);
                assert_eq!(c.time_ms, info[0][4].as_i64().unwrap());
                // 匿名：编号是 0、昵称打码，标记成名字不完整。
                assert_eq!(c.user.id, 0);
                assert!(c.user.name.ends_with("***") && c.user.name_incomplete);
                match info[3].as_array().unwrap().as_slice() {
                    [] => assert_eq!(c.badge, None),
                    m => {
                        let b = c.badge.unwrap();
                        assert_eq!(u64::from(b.level), m[0].as_u64().unwrap());
                        assert_eq!(b.this_room, m[3] == 5050);
                    }
                }
                assert!(!c.is_streamer && !c.is_moderator && c.member.is_none());
            }
            "INTERACT_WORD_V2" => {
                let Event::Enter(u) = one(&raw) else {
                    panic!("{raw}")
                };
                assert!(u.id == 0 && u.name_incomplete && u.name.starts_with("样本观众"));
            }
            "SEND_GIFT_V2" => {
                let Event::Gift(g) = one(&raw) else { panic!() };
                // 录音里 5 条都是 100 金瓜子一个的礼物：0.1 元。
                assert!(
                    g.paid && g.count == 1 && g.total == Yuan::from_milli(100),
                    "{g:?}"
                );
                assert!(["粉丝团灯牌", "人气票"].contains(&g.name.as_str()));
                assert!(g.combo_id.unwrap().starts_with("batch:gift:combo_id:"));
                assert!(g.user.name_incomplete && g.user.id == 0);
            }
            "ONLINE_RANK_COUNT" | "WATCHED_CHANGE" | "LIKE_INFO_V3_UPDATE" => {
                let (kind, key) = match cmd.as_str() {
                    "ONLINE_RANK_COUNT" => (CountKind::OnlineRank, "count"),
                    "WATCHED_CHANGE" => (CountKind::Watched, "num"),
                    _ => (CountKind::Likes, "click_count"),
                };
                let value = v["data"][key].as_u64().unwrap();
                assert_eq!(one(&raw), Event::Count { kind, value });
            }
            _ => assert_eq!(
                parse_message(raw.as_bytes(), &CTX).1,
                Parsed::Ignored,
                "{cmd}"
            ),
        }
    }
    for want in [
        "DANMU_MSG",
        "INTERACT_WORD_V2",
        "SEND_GIFT_V2",
        "ONLINE_RANK_COUNT",
        "LOG_IN_NOTICE",
    ] {
        assert!(seen.contains_key(want), "{want} {seen:?}");
    }
}

#[test]
fn synthetic_messages_without_real_samples() {
    let got: Vec<Parsed> = lines("synthetic.jsonl")
        .iter()
        .map(|(_, raw)| parse_message(raw.as_bytes(), &CTX).1)
        .collect();
    let ev = |i: usize| match &got[i] {
        Parsed::Events(e) => e[0].clone(),
        other => panic!("{i}: {other:?}"),
    };
    let Event::Gift(g) = ev(0) else { panic!() };
    assert!(g.paid && g.count == 3 && g.total == Yuan::from_milli(300));
    let Event::Gift(g) = ev(1) else { panic!() };
    assert!(
        !g.paid && g.total == Yuan::default() && g.combo_id.is_none(),
        "银瓜子的礼物免费"
    );
    assert_eq!(got[2], Parsed::Ignored, "连击汇总不交事件");
    let Event::SuperChat(s) = ev(3) else { panic!() };
    assert_eq!(
        (s.price, s.id, s.text.as_str()),
        (Yuan::from_yuan(30), 7001, "主播加油")
    );
    let Event::Membership(m) = ev(4) else {
        panic!()
    };
    assert_eq!(
        (m.tier, m.months, m.price),
        (MemberTier::Captain, 1, Yuan::from_yuan(198))
    );
    assert!(matches!(ev(5), Event::Follow(_)));
    assert!(matches!(ev(6), Event::Share(_)));
    assert_eq!(ev(7), Event::LiveStart);
    assert_eq!(ev(8), Event::LiveEnd);
    let Event::Chat(c) = ev(9) else { panic!() };
    assert!(c.is_streamer && !c.user.name_incomplete && c.member == Some(MemberTier::Captain));
    assert!(c.badge.unwrap().this_room);
}

/// 进仓库的样本必须是编的：用户编号只能是 0、1001～1999、2001，昵称只能是编的，头像只能是假地址。
/// 和录音逐个对照的检查在实验目录的 `check_samples.py`（录音不进仓库）。
#[test]
fn samples_are_anonymized() {
    let mut total = 0;
    for file in ["messages.jsonl", "synthetic.jsonl", "compressed.hex"] {
        total += std::fs::metadata(format!("{}/tests/data/{file}", env!("CARGO_MANIFEST_DIR")))
            .unwrap()
            .len();
    }
    assert!(total < 200 * 1024, "{total}");
    for file in ["messages.jsonl", "synthetic.jsonl"] {
        for (_, raw) in lines(file) {
            for (i, _) in raw.match_indices("/face/") {
                assert!(raw[..i].ends_with("https://example.invalid"), "{raw}");
            }
            if let (_, Parsed::Events(evs)) = parse_message(raw.as_bytes(), &CTX) {
                for u in evs.iter().filter_map(users) {
                    assert!(matches!(u.id, 0 | 1001..=1999 | 2001), "{u:?}");
                    assert!(
                        u.name.starts_with("样本观众") || u.name == "主播甲",
                        "{u:?}"
                    );
                }
            }
        }
    }
}
