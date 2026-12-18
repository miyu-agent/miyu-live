//! 规则 11（有上限），`handle` 和 `deadline` 一致，晚叫了按时刻的先后补上。

use super::{config_with, gift, said, super_chat};
use crate::{
    Category, DONORS_MAX, ECHO_IDS_MAX, ECHO_MAX, GIFTS_MAX, Input, Output, Sieve, TRACE_MAX, Via,
};

#[test]
fn rule11_ten_thousand_distinct_people_and_texts_do_not_grow_the_tables() {
    let config = config_with(|c| c.pool_size = 10_000);
    let mut sieve = Sieve::new(config);
    sieve.trace(true);
    for i in 0..10_000u64 {
        let event = match i % 4 {
            0 => said(i + 1, "观众", &format!("第{i}句")),
            1 => said(i + 1, "观众", "同一句"),
            2 => gift(i + 1, &format!("观众{i}"), "小花", 1, 100),
            _ => gift(i + 1, "观众", &format!("礼物{i}"), 1, 2_000),
        };
        sieve.handle(i / 10, Input::Event(event));
        let held = sieve.held();
        assert!(held.echoes <= ECHO_MAX);
        assert!(held.echo_ids <= ECHO_MAX * ECHO_IDS_MAX);
        assert!(held.gifts <= GIFTS_MAX);
        assert!(held.pool <= crate::POOL_MAX, "配置再大也不超过上限");
        assert!(held.donors <= DONORS_MAX);
        assert!(held.donor_names <= 2 * sieve.config().digest_names);
        assert!(held.dropped <= TRACE_MAX);
    }
    let s = sieve.stats();
    assert!(s.gift_flushed > 0, "礼物表满过");
    assert!(s.echo > 0 && s.pool_full > 0);
    // 都到点以后，什么都不留。
    while let Some(at) = sieve.deadline() {
        sieve.handle(at, Input::Tick);
    }
    let held = sieve.held();
    assert_eq!(
        (held.gifts, held.echoes, held.pool, held.donors),
        (0, 0, 0, 0)
    );
}

#[test]
fn tick_at_the_deadline_always_does_something_or_moves_the_deadline_later() {
    let config = config_with(|c| c.names = vec!["小助".into()]);
    let mut sieve = Sieve::new(config);
    let mut at = 0;
    for i in 0..200u64 {
        at += i % 7 * 300;
        let event = match i % 5 {
            0 => said(i % 9, "观众", "刷屏刷屏"),
            1 => said(i, "观众", &format!("小助 第{i}次")),
            2 => gift(i % 3, "观众", "小花", 1, 300),
            3 => super_chat(i, "观众", "留言", 30),
            _ => said(i, "观众", &format!("问题{i}?")),
        };
        sieve.handle(at, Input::Event(event));
        assert!(sieve.deadline().is_none_or(|d| d > at));
    }
    let mut ticks = 0;
    while let Some(due) = sieve.deadline() {
        let before = (sieve.held(), sieve.stats());
        let out = sieve.handle(due, Input::Tick);
        let after = (sieve.held(), sieve.stats());
        let next = sieve.deadline();
        assert!(
            !out.is_empty() || before != after || next.is_none_or(|n| n > due),
            "在 {due} 原地打转"
        );
        assert!(next.is_none_or(|n| n > due));
        ticks += 1;
        assert!(ticks < 10_000);
    }
    assert!(ticks > 0);
}

#[test]
fn a_late_call_handles_what_was_due_in_time_order() {
    // 令牌在 3 秒回来，池里那条 10 秒过期：调用者到 20 秒才叫，也得先放它出去，不能当作过期。
    let config = config_with(|c| c.plain.burst = 1);
    let mut sieve = Sieve::new(config);
    sieve.handle(0, Input::Event(said(1, "甲", "第一句")));
    sieve.handle(1, Input::Event(said(2, "乙", "第二句")));
    assert_eq!(sieve.deadline(), Some(3_000));
    let out = sieve.handle(20_000, Input::Tick);
    assert!(
        matches!(&out[..], [Output::Line(l)] if l.text == "第二句" && l.via == Via::Plain),
        "{out:?}"
    );
    assert_eq!(sieve.stats().pool_expired, 0);
}

#[test]
fn a_late_call_closes_gift_windows_before_handling_the_new_piece() {
    let mut sieve = Sieve::new(crate::Config::default());
    sieve.handle(0, Input::Event(gift(1, "甲", "花", 1, 1_000)));
    // 窗口在 5 秒结束；6 秒才来的同一种礼物是新的一份。
    let out = sieve.handle(6_000, Input::Event(gift(1, "甲", "花", 1, 1_000)));
    assert!(
        matches!(&out[..], [Output::Line(l)] if matches!(&l.category, Category::Paid { amount, .. } if amount.milli == 1_000)),
        "{out:?}"
    );
    assert_eq!(sieve.held().gifts, 1);
}
