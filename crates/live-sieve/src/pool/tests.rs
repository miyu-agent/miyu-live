//! 候选池和分数：挑最高的、一样挑新的；满了挤最低的、一样挤最早的；等满了出池；分数每一项。

use super::{Candidate, Facts, Pool, score};
use crate::{Category, Line, Scores, Via, Who};

fn item(text: &str, score: i64, seq: u64, at: u64, named: bool) -> Candidate {
    Candidate {
        line: Line {
            who: Who {
                id: seq,
                name: "观众".into(),
                name_incomplete: false,
                streamer: false,
                moderator: false,
                member: None,
                badge: None,
            },
            text: text.into(),
            text_removed: false,
            category: if named {
                Category::Named
            } else {
                Category::Plain
            },
            via: Via::Free,
            at,
        },
        score,
        seq,
    }
}

fn texts(items: &[Candidate]) -> Vec<&str> {
    items.iter().map(|c| c.line.text.as_str()).collect()
}

#[test]
fn takes_the_highest_and_the_newest_on_ties() {
    let mut pool = Pool::default();
    assert!(pool.push(item("甲", 1, 1, 0, false), 8).is_none());
    assert!(pool.push(item("乙", 5, 2, 0, false), 8).is_none());
    assert!(pool.push(item("丙", 5, 3, 0, false), 8).is_none());
    assert!(pool.push(item("丁", 0, 4, 0, true), 8).is_none());
    let order: Vec<String> = std::iter::from_fn(|| pool.take_best(false))
        .map(|c| c.line.text)
        .collect();
    assert_eq!(order, ["丙", "乙", "甲", "丁"]);
}

#[test]
fn named_only_takes_only_named() {
    let mut pool = Pool::default();
    pool.push(item("普通", 50, 1, 0, false), 8);
    pool.push(item("叫名字", 1, 2, 0, true), 8);
    assert!(pool.has_named());
    assert_eq!(
        pool.take_best(true).map(|c| c.line.text),
        Some("叫名字".into())
    );
    assert!(!pool.has_named());
    assert!(pool.take_best(true).is_none());
    assert_eq!(pool.len(), 1);
}

#[test]
fn full_pool_pushes_out_the_lowest_and_the_oldest_on_ties() {
    let mut pool = Pool::default();
    pool.push(item("低旧", 1, 1, 0, false), 3);
    pool.push(item("低新", 1, 2, 0, false), 3);
    pool.push(item("高", 9, 3, 0, false), 3);
    let out = pool.push(item("中", 5, 4, 0, false), 3);
    assert_eq!(out.map(|c| c.line.text), Some("低旧".into()));
    // 比池里的都低：挤掉它自己。
    let out = pool.push(item("更低", 0, 5, 0, false), 3);
    assert_eq!(out.map(|c| c.line.text), Some("更低".into()));
    // 和最低的一样：池里那条更早，挤池里的。
    let out = pool.push(item("一样低", 1, 6, 0, false), 3);
    assert_eq!(out.map(|c| c.line.text), Some("低新".into()));
    assert_eq!(pool.len(), 3);
    // 池的大小是 0：什么都留不下。
    let out = Pool::default().push(item("零", 9, 7, 0, false), 0);
    assert!(out.is_some());
}

#[test]
fn expire_takes_out_what_waited_long_enough_in_order() {
    let mut pool = Pool::default();
    pool.push(item("早", 1, 1, 1_000, false), 8);
    pool.push(item("晚", 9, 2, 5_000, false), 8);
    assert_eq!(pool.next_expiry(10_000), Some(11_000));
    assert!(pool.expire(10_999, 10_000).is_empty());
    assert_eq!(texts(&pool.expire(11_000, 10_000)), ["早"]);
    assert_eq!(pool.next_expiry(10_000), Some(15_000));
    assert_eq!(texts(&pool.expire(99_000, 10_000)), ["晚"]);
    assert!(pool.is_empty());
    assert_eq!(pool.next_expiry(10_000), None);
}

#[test]
fn every_part_of_the_score_uses_its_config_value() {
    let s = Scores {
        question: 10,
        badge_level: 2,
        badge_level_max: 3,
        member: 7,
        short: -4,
        short_chars: 2,
        named: 100,
    };
    let base = Facts {
        chars: 5,
        ..Facts::default()
    };
    assert_eq!(score(&s, &base), 0);
    let q = Facts {
        question: true,
        ..base
    };
    assert_eq!(score(&s, &q), 10);
    let badge = Facts {
        badge_level: Some(2),
        ..base
    };
    assert_eq!(score(&s, &badge), 4);
    let high = Facts {
        badge_level: Some(20),
        ..base
    };
    assert_eq!(score(&s, &high), 6, "等级最多按 3 级算");
    let member = Facts {
        member: true,
        ..base
    };
    assert_eq!(score(&s, &member), 7);
    for (chars, want) in [(0, -4), (1, -4), (2, -4), (3, 0)] {
        let short = Facts { chars, ..base };
        assert_eq!(score(&s, &short), want, "{chars} 个字");
    }
    let named = Facts {
        named: true,
        ..base
    };
    assert_eq!(score(&s, &named), 100);
    let all = Facts {
        question: true,
        badge_level: Some(1),
        member: true,
        chars: 1,
        named: true,
    };
    assert_eq!(score(&s, &all), 10 + 2 + 7 - 4 + 100);
}
