//! 身份、名字、`kind`、`words` 的每一种写法。

use live_event::Yuan;
use live_sieve::{Category, Digest, Line, Live, Output, Paid, Via, Who};

use super::{Entry, Kind, entry};

fn who(id: u64, name: &str, incomplete: bool, streamer: bool) -> Who {
    Who {
        id,
        name: name.into(),
        name_incomplete: incomplete,
        streamer,
        moderator: false,
        member: None,
        badge: None,
    }
}

fn line(who: Who, text: &str, category: Category) -> Output {
    Output::Line(Line {
        who,
        text: text.into(),
        text_removed: false,
        category,
        via: Via::Plain,
        at: 0,
    })
}

fn gift() -> Category {
    Category::Paid {
        amount: Yuan::from_yuan(5),
        what: Paid::Gift {
            name: "小花花".into(),
            count: 1,
        },
    }
}

#[test]
fn identities_follow_the_table() {
    let cases = [
        (who(2001, "样本主播", false, true), "live:owner"),
        (who(1001, "样本观众甲", false, false), "live:u1001"),
        (who(0, "样***", true, false), "live:anon"),
    ];
    for (who, external) in cases {
        let got = entry(&line(who, "你好", Category::Plain)).unwrap();
        assert_eq!(got.external, external);
        assert_eq!(got.kind, Kind::Plain);
        assert!(got.words.is_empty());
    }
}

/// 付费的：`words` 是昵称，名字不完整（打码、编号 0、被禁词拿掉）时是空的。叫了名字的是 `named`。
#[test]
fn kinds_and_words() {
    let full = entry(&line(who(1001, "样本观众甲", false, false), "", gift())).unwrap();
    assert_eq!(
        full,
        Entry {
            external: "live:u1001".into(),
            name: "样本观众甲".into(),
            text: "(gift: 小花花 x1, 5 yuan)".into(),
            kind: Kind::Paid,
            words: vec!["样本观众甲".into()],
            judged: false,
        }
    );
    assert_eq!(full.kind.as_str(), "paid");
    let masked = entry(&line(who(0, "样***", true, false), "", gift())).unwrap();
    assert_eq!((masked.kind, masked.words.len()), (Kind::Paid, 0));
    let removed = entry(&line(who(1002, "", true, false), "", gift())).unwrap();
    assert_eq!(removed.words.len(), 0);
    assert_eq!(removed.from(), "live:u1002");
    let named = entry(&line(
        who(1003, "样本观众乙", false, false),
        "小助手在吗",
        Category::Named,
    ))
    .unwrap();
    assert_eq!(
        (named.kind.as_str(), named.text.as_str()),
        ("named", "小助手在吗")
    );
    let owner = entry(&line(who(2001, "样本主播", false, true), "", gift())).unwrap();
    assert_eq!(owner.external, "live:owner");
}

/// 摘要是 `live:audience`、名字 `audience`、`plain`；开播下播不进会话；名字截到 64 个字。
#[test]
fn digests_live_and_long_names() {
    let echo = entry(&Output::Digest(Digest::Echo {
        text: "来了".into(),
        people: 6,
        messages: 6,
    }))
    .unwrap();
    assert_eq!(
        (
            echo.external.as_str(),
            echo.name.as_str(),
            echo.kind,
            echo.from()
        ),
        ("live:audience", "audience", Kind::Plain, "audience")
    );
    assert_eq!(echo.text, "(6 viewers sent) 来了");
    assert_eq!(entry(&Output::Live(Live::Start)), None);
    assert_eq!(entry(&Output::Live(Live::End)), None);
    let long = "名".repeat(80);
    let got = entry(&line(who(1004, &long, false, false), "嗯", Category::Plain)).unwrap();
    assert_eq!(got.name.chars().count(), 64);
}

/// 哪几条先判接不接、照先后交出去（施工 LV-35 丁）：观众的普通弹幕、点名的弹幕、刷屏的摘要要判；付费的、主播和房管的
/// 弹幕、小礼物的摘要（施工 LV-48 甲）不判、马上交。
#[test]
fn only_unpaid_viewer_lines_and_digests_are_judged() {
    let viewer = who(1001, "样本观众甲", false, false);
    let moderator = Who {
        moderator: true,
        ..who(1002, "样本房管", false, false)
    };
    let cases = [
        (line(viewer.clone(), "你好", Category::Plain), true),
        (line(viewer.clone(), "小助手在吗", Category::Named), true),
        (line(viewer, "", gift()), false),
        (
            line(who(2001, "样本主播", false, true), "欢迎", Category::Plain),
            false,
        ),
        (line(moderator, "注意秩序", Category::Plain), false),
        (
            Output::Digest(Digest::Echo {
                text: "来了".into(),
                people: 6,
                messages: 6,
            }),
            true,
        ),
        (
            Output::Digest(Digest::SmallGifts {
                names: vec!["样本观众甲".into()],
                people: 1,
                count: 2,
                total: Yuan::from_milli(200),
            }),
            false,
        ),
    ];
    for (output, judged) in cases {
        let got = entry(&output).unwrap();
        assert_eq!(got.judged, judged, "{output:?}");
    }
}

/// 小礼物的摘要（施工 LV-48 甲）：照付费的交，`kind` 是 `paid`，`words` 是空的，不判；身份照旧是 `live:audience`。
#[test]
fn small_gift_digests_go_out_as_paid_without_words() {
    let got = entry(&Output::Digest(Digest::SmallGifts {
        names: vec!["样本观众甲".into(), "样本观众乙".into()],
        people: 2,
        count: 3,
        total: Yuan::from_milli(300),
    }))
    .unwrap();
    assert_eq!(
        (got.external.as_str(), got.kind, got.judged),
        ("live:audience", Kind::Paid, false)
    );
    assert!(got.words.is_empty());
}
