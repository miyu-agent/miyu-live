//! 令牌桶：开始是满的、攒不超过上限、整数算不攒误差、`next_at` 说的时刻正好有一个整的令牌。

use super::Bucket;
use crate::Budget;

fn bucket(per_minute: u64, burst: u64) -> Bucket {
    Bucket::new(Budget { per_minute, burst })
}

#[test]
fn starts_full_and_never_holds_more_than_the_burst() {
    let mut b = bucket(20, 5);
    for _ in 0..5 {
        assert!(b.take(0));
    }
    assert!(!b.take(0));
    // 很久以后也只有 5 个。
    let mut taken = 0;
    while b.take(10_000_000) {
        taken += 1;
    }
    assert_eq!(taken, 5);
}

#[test]
fn twenty_a_minute_comes_back_every_three_seconds() {
    let mut b = bucket(20, 5);
    for _ in 0..5 {
        assert!(b.take(0));
    }
    assert_eq!(b.next_at(), Some(3_000));
    assert!(!b.take(2_999));
    assert!(b.take(3_000));
    assert_eq!(b.next_at(), Some(6_000));
}

#[test]
fn uneven_rates_do_not_drift() {
    // 每分钟 7 个：一个令牌 8571.43 毫秒。一个小时里一毫秒一毫秒地补，正好回来 420 个。攒的上限是 2，一回来就拿走，
    // 碰不到上限（碰到上限时多出来的零头本来就该丢）。
    let mut b = bucket(7, 2);
    assert!(b.take(0) && b.take(0));
    let mut got = 0;
    for now in 1..=3_600_000u64 {
        if b.take(now) {
            got += 1;
        }
    }
    assert_eq!(got, 420);
    // 按 next_at 跳着叫，结果一样。
    let mut b = bucket(7, 2);
    assert!(b.take(0) && b.take(0));
    let mut got = 0;
    while let Some(at) = b.next_at() {
        if at > 3_600_000 {
            break;
        }
        assert!(b.take(at), "next_at {at} 时应当有令牌");
        assert!(at > 0);
        got += 1;
    }
    assert_eq!(got, 420);
}

#[test]
fn next_at_is_exact_and_never_early() {
    for per_minute in [1, 3, 7, 10, 13, 20, 40, 59, 61, 997] {
        let mut b = bucket(per_minute, 2);
        assert!(b.take(0) && b.take(0));
        let mut now = 0;
        for _ in 0..50 {
            let Some(at) = b.next_at() else {
                panic!("{per_minute}")
            };
            assert!(at > now);
            let mut early = b.clone();
            assert!(!early.take(at - 1), "{per_minute}: 早一毫秒不该有");
            assert!(b.take(at), "{per_minute}: {at} 应当有");
            now = at;
        }
        assert!(b.milli() < 1_000);
    }
}

#[test]
fn zero_rate_or_zero_burst_never_comes_back() {
    let mut b = bucket(0, 2);
    assert!(b.take(0) && b.take(0));
    assert_eq!(b.next_at(), None);
    assert!(!b.take(u64::MAX / 2));
    let mut b = bucket(20, 0);
    assert!(!b.take(0));
    assert_eq!(b.next_at(), None);
}

/// 改每分钟回来几个（施工 LV-41 乙）：改以前照旧的数补到那一刻，攒着的不动；之后照新的数回。
#[test]
fn a_new_rate_keeps_what_is_saved_and_applies_from_then_on() {
    let mut b = bucket(20, 5);
    for _ in 0..5 {
        assert!(b.take(0));
    }
    // 1.5 秒照每分钟 20 个回来半个；改成每分钟 60 个以后，再 0.5 秒凑满一个。
    b.set_per_minute(1_500, 60);
    assert_eq!(b.milli(), 500);
    assert_eq!(b.next_at(), Some(2_000));
    assert!(!b.take(1_999));
    assert!(b.take(2_000));
    // 改成 0：不再回来。
    b.set_per_minute(2_000, 0);
    assert_eq!(b.next_at(), None);
}
