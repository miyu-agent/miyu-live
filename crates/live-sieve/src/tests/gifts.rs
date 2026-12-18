//! 规则 5（礼物合并）、7（小礼物摘要）。

use live_event::{Event, Yuan};

use super::{digests, gift, lines, run};
use crate::{Category, Config, Digest, Line, Paid};

fn paid(line: &Line) -> (String, u32, u64) {
    match &line.category {
        Category::Paid {
            amount,
            what: Paid::Gift { name, count },
        } => (name.clone(), *count, amount.milli),
        other => panic!("{other:?}"),
    }
}

#[test]
fn rule5_same_person_same_gift_merges_and_the_window_restarts_each_time() {
    // 0、2.5、5、7.5 秒各来一份：窗口每次从这一条重新算 3 秒，7.5 秒那一份以后到 10.5 秒结束；但从第一份算最长 8 秒，所以
    // 8 秒结束（施工 LV-48 乙）。
    let events = vec![
        (0, gift(7, "甲", "花", 1, 500)),
        (2_500, gift(7, "甲", "花", 2, 1_000)),
        (5_000, gift(7, "甲", "花", 1, 500)),
        (7_500, gift(7, "甲", "花", 1, 500)),
    ];
    let (_, out) = run(Config::default(), &events, 100_000);
    let got = lines(&out);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].0, 8_000, "最长并 8 秒");
    assert_eq!(paid(got[0].1), ("花".into(), 5, 2_500));
    assert_eq!(got[0].1.at, 0, "时刻是第一份进来的");
}

#[test]
fn rule5_window_is_three_seconds_after_the_last_piece() {
    let events = vec![
        (0, gift(7, "甲", "花", 1, 1_000)),
        (2_000, gift(7, "甲", "花", 1, 1_000)),
    ];
    let (_, out) = run(Config::default(), &events, 100_000);
    let got = lines(&out);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].0, 5_000);
    assert_eq!(paid(got[0].1), ("花".into(), 2, 2_000));
    // 隔了 3 秒才来的不并：前一份 3 秒到点就出，后一份另算。
    let apart = vec![
        (0, gift(7, "甲", "花", 1, 1_000)),
        (3_000, gift(7, "甲", "花", 1, 1_000)),
    ];
    let (_, out) = run(Config::default(), &apart, 100_000);
    let times: Vec<u64> = lines(&out).iter().map(|(at, _)| *at).collect();
    assert_eq!(times, [3_000, 6_000]);
}

#[test]
fn rule5_long_streams_split_at_eight_seconds_and_money_adds_up() {
    // 每 2 秒一份，一共 30 秒：每份最长并 8 秒（第 0、2、4、6 秒是一份），最后 24、26、28 秒那一份在 28 秒以后 3 秒出。
    let events: Vec<(u64, Event)> = (0..15u64)
        .map(|i| (i * 2_000, gift(7, "甲", "花", 1, 1_000)))
        .collect();
    let (_, out) = run(Config::default(), &events, 100_000);
    let got = lines(&out);
    let counts: Vec<u32> = got.iter().map(|(_, l)| paid(l).1).collect();
    assert_eq!(counts, [4, 4, 4, 3]);
    let times: Vec<u64> = got.iter().map(|(at, _)| *at).collect();
    assert_eq!(times, [8_000, 16_000, 24_000, 31_000]);
    let total: u64 = got.iter().map(|(_, l)| paid(l).2).sum();
    assert_eq!(total, 15_000);
}

#[test]
fn rule5_different_people_or_gifts_do_not_merge() {
    let events = vec![
        (0, gift(1, "甲", "花", 1, 1_000)),
        (1, gift(2, "乙", "花", 1, 1_000)),
        (2, gift(1, "甲", "火箭", 1, 1_000)),
    ];
    let (_, out) = run(Config::default(), &events, 100_000);
    assert_eq!(lines(&out).len(), 3);
}

#[test]
fn rule5_id_zero_merges_by_nickname_and_gift() {
    let events = vec![
        (0, gift(0, "甲***", "花", 1, 1_000)),
        (1, gift(0, "甲***", "花", 1, 1_000)),
        (2, gift(0, "乙***", "花", 1, 1_000)),
        (3, gift(0, "甲***", "火箭", 1, 1_000)),
    ];
    let (_, out) = run(Config::default(), &events, 100_000);
    let mut got: Vec<(String, String, u32)> = lines(&out)
        .iter()
        .map(|(_, l)| {
            let (gift, count, _) = paid(l);
            (l.who.name.clone(), gift, count)
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        [
            ("乙***".to_string(), "花".to_string(), 1),
            ("甲***".to_string(), "火箭".to_string(), 1),
            ("甲***".to_string(), "花".to_string(), 2),
        ]
    );
}

#[test]
fn rule5_merged_small_gifts_reaching_the_threshold_go_out() {
    // 每份 0.1 元，并了 10 份正好 1 元：到了门槛。
    let events: Vec<(u64, Event)> = (0..10u64)
        .map(|i| (i * 100, gift(7, "甲", "小花", 1, 100)))
        .collect();
    let (_, out) = run(Config::default(), &events, 200_000);
    assert_eq!(lines(&out).len(), 1);
    assert!(digests(&out).is_empty());
}

#[test]
fn rule5_and_7_small_and_free_gifts_go_to_the_digest_not_alone() {
    let mut events = vec![
        (0, gift(1, "甲", "小花", 1, 100)),
        (1_000, gift(2, "乙", "小花", 3, 300)),
        (2_000, gift(3, "丙", "免费", 5, 0)),
    ];
    events.push((3_000, gift(1, "甲", "小花", 1, 100)));
    let (sieve, out) = run(Config::default(), &events, 200_000);
    assert!(lines(&out).is_empty(), "{out:?}");
    let got = digests(&out);
    assert_eq!(got.len(), 1);
    // 甲的头一份最早并完（0 秒 + 3 秒；3 秒那一份正好在窗口到点时来，另起一份），从那时起 15 秒出摘要；名字照并完的
    // 先后：甲、乙（4 秒）、丙（5 秒），甲后来那一份不再多列一次（施工 LV-48 乙把窗口改成 3 秒以后先后变了）。
    assert_eq!(got[0].0, 18_000);
    assert_eq!(
        got[0].1,
        &Digest::SmallGifts {
            names: vec!["甲".into(), "乙".into(), "丙".into()],
            people: 3,
            count: 10,
            total: Yuan::from_milli(500),
        }
    );
    // 并完的小礼物有四份：甲的两份（3 秒窗口里没并上）、乙、丙。
    assert_eq!(sieve.stats().small_gifts, 4);
}

#[test]
fn rule7_lists_at_most_five_names_with_complete_names_first() {
    let mut events = Vec::new();
    for i in 0..4u64 {
        events.push((i, gift(0, &format!("{i}***"), "小花", 1, 100)));
    }
    for i in 0..4u64 {
        events.push((10 + i, gift(100 + i, &format!("观众{i}"), "小花", 1, 100)));
    }
    let (_, out) = run(Config::default(), &events, 200_000);
    let got = digests(&out);
    assert_eq!(got.len(), 1);
    let Digest::SmallGifts { names, people, .. } = got[0].1 else {
        panic!("{got:?}")
    };
    assert_eq!(*people, 8);
    assert_eq!(
        names,
        &["观众0", "观众1", "观众2", "观众3", "0***"].map(String::from)
    );
}

#[test]
fn rule7_at_most_one_digest_every_fifteen_seconds_and_none_without_gifts() {
    let events: Vec<(u64, Event)> = (0..30u64)
        .map(|i| (i * 10_000, gift(i + 1, &format!("观众{i}"), "小花", 1, 100)))
        .collect();
    let (_, out) = run(Config::default(), &events, 1_000_000);
    let times: Vec<u64> = digests(&out).iter().map(|(at, _)| *at).collect();
    assert!(times.len() >= 10, "{times:?}");
    // 头一份在 0 秒进来、3 秒并完，从那时起 15 秒出第一条（施工 LV-48 甲：从 60 秒改成 15 秒）。
    assert_eq!(times[0], 18_000);
    for pair in times.windows(2) {
        assert!(pair[1] - pair[0] >= 15_000, "{times:?}");
    }
    let people: u32 = digests(&out)
        .iter()
        .map(|(_, d)| match d {
            Digest::SmallGifts { people, .. } => *people,
            Digest::Echo { .. } => 0,
        })
        .sum();
    assert_eq!(people, 30, "每个人都进了某一条摘要");
    let (_, out) = run(Config::default(), &[], 1_000_000);
    assert!(out.is_empty());
}
