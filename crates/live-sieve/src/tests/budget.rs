//! 运行当中改普通弹幕的预算（施工 LV-41 乙）：之后照新的数放，已经放过的不追回，桶里攒着的令牌不动，别的配置不变。

use super::{config_with, said};
use crate::{Budget, Input, Output, Sieve};

/// 从 `from` 起每秒来一条不一样的普通弹幕，一共 `count` 条；交回放出来的普通弹幕有几条（到点的事都补上）。
fn feed(sieve: &mut Sieve, from: u64, count: u64) -> usize {
    let mut passed = 0;
    for n in 0..count {
        let at = from + n * 1_000;
        let text = format!("第{from}-{n}句话");
        passed += count_lines(&sieve.handle(at, Input::Event(said(1000 + n, "观众", &text))));
    }
    passed
}

fn count_lines(out: &[Output]) -> usize {
    out.iter()
        .filter(|output| matches!(output, Output::Line(_)))
        .count()
}

/// 每分钟 2 条、攒不超过 1 条：头一分钟每秒一条只放 2～3 条；改成每分钟 60 条以后，下一分钟每秒一条都放。改回 2 条，
/// 再下一分钟又只放 2～3 条。攒的上限、别的配置不变；改的那一刻桶里没有令牌，不补发。
#[test]
fn a_new_budget_applies_from_the_next_line() {
    let mut sieve = Sieve::new(config_with(|c| {
        c.plain = Budget {
            per_minute: 2,
            burst: 1,
        };
        c.pool_size = 0;
    }));
    let before = feed(&mut sieve, 0, 60);
    assert!((2..=3).contains(&before), "{before}");
    let flushed = sieve.set_plain_budget(60_000, 60);
    assert_eq!(
        count_lines(&flushed),
        0,
        "nothing is handed out at the change"
    );
    assert_eq!(
        sieve.config().plain,
        Budget {
            per_minute: 60,
            burst: 1
        }
    );
    let after = feed(&mut sieve, 60_500, 60);
    assert!(after >= 59, "{after}");
    sieve.set_plain_budget(120_500, 2);
    let back = feed(&mut sieve, 121_000, 60);
    assert!((1..=3).contains(&back), "{back}");
    assert_eq!(sieve.stats().clock_back, 0);
}

/// 改的时候比上一次交的还早：按上一次算、记一次时钟往回走。
#[test]
fn an_earlier_time_counts_as_the_last_one() {
    let mut sieve = Sieve::new(config_with(|_| {}));
    sieve.handle(5_000, Input::Event(said(1, "观众", "你好")));
    sieve.set_plain_budget(1_000, 30);
    assert_eq!(sieve.stats().clock_back, 1);
    assert_eq!(sieve.config().plain.per_minute, 30);
}
