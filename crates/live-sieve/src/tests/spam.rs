//! 规则 6：刷屏合并。

use live_event::Event;

use super::{config_with, digests, run, said, texts};
use crate::{Config, Digest, ECHO_MAX};

#[test]
fn rule6_first_goes_on_repeats_are_counted_and_a_digest_comes_at_window_end() {
    // 写法不一样、归一以后一样：首尾标点、全角、大小写、连着重复。
    let forms = [
        "上车上车",
        "上车上车！",
        "【上车上车】",
        "  上车上车 ",
        "上车上车。。。",
        "上车上车~",
    ];
    let events: Vec<(u64, Event)> = forms
        .iter()
        .enumerate()
        .map(|(i, text)| {
            let i = u64::try_from(i).unwrap_or(0);
            (i * 1_000, said(i + 1, &format!("观众{i}"), text))
        })
        .collect();
    let (sieve, out) = run(Config::default(), &events, 100_000);
    assert_eq!(texts(&out), ["上车上车"]);
    assert_eq!(sieve.stats().echo, 5);
    let got = digests(&out);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].0, 15_000, "窗口从第一条起 15 秒");
    assert_eq!(
        got[0].1,
        &Digest::Echo {
            text: "上车上车".into(),
            people: 6,
            messages: 6,
        }
    );
}

#[test]
fn rule6_fewer_than_five_people_give_no_digest() {
    let events: Vec<(u64, Event)> = (0..4u64).map(|i| (i, said(i + 1, "观众", "gg"))).collect();
    let (sieve, out) = run(Config::default(), &events, 100_000);
    assert_eq!(texts(&out), ["gg"]);
    assert!(digests(&out).is_empty());
    assert_eq!(sieve.stats().echo, 3);
}

#[test]
fn rule6_one_person_repeating_is_one_person_but_id_zero_counts_messages() {
    let same: Vec<(u64, Event)> = (0..8u64).map(|i| (i, said(42, "甲", "哈哈哈哈"))).collect();
    let (_, out) = run(Config::default(), &same, 100_000);
    assert!(digests(&out).is_empty(), "同一个人发 8 次只算 1 人");
    let anonymous: Vec<(u64, Event)> = (0..5u64)
        .map(|i| (i, said(0, "甲***", "哈哈哈哈")))
        .collect();
    let (_, out) = run(Config::default(), &anonymous, 100_000);
    let got = digests(&out);
    assert!(
        matches!(
            got[..],
            [(
                _,
                Digest::Echo {
                    people: 5,
                    messages: 5,
                    ..
                }
            )]
        ),
        "{got:?}"
    );
}

#[test]
fn rule6_after_the_window_the_same_text_goes_on_again() {
    let events = vec![
        (0, said(1, "甲", "晚上好")),
        (14_999, said(2, "乙", "晚上好")),
        (15_000, said(3, "丙", "晚上好")),
    ];
    let (sieve, out) = run(Config::default(), &events, 100_000);
    assert_eq!(texts(&out), ["晚上好", "晚上好"]);
    assert_eq!(sieve.stats().echo, 1);
}

#[test]
fn rule6_echo_from_is_read_from_config() {
    let config = config_with(|c| c.echo_from = 2);
    let events = vec![(0, said(1, "甲", "好耶")), (1, said(2, "乙", "好耶！"))];
    let (_, out) = run(config, &events, 100_000);
    assert_eq!(digests(&out).len(), 1);
}

#[test]
fn rule6_the_table_keeps_at_most_256_sentences_and_drops_the_oldest() {
    let config = config_with(|c| {
        c.plain.burst = 1_000;
        c.plain.per_minute = 60_000;
    });
    let events: Vec<(u64, Event)> = (0..300u64)
        // 不用连着三个一样的数字（「第111句」归一以后和「第11句」一样）。
        .map(|i| {
            (
                i,
                said(i + 1, "观众", &format!("第{}段{}句", i / 10, i % 10)),
            )
        })
        .collect();
    let mut sieve = crate::Sieve::new(config);
    let out = super::drive(&mut sieve, &events, 299);
    assert_eq!(texts(&out).len(), 300);
    assert_eq!(sieve.held().echoes, ECHO_MAX);
    assert_eq!(sieve.stats().echo_evicted, 300 - 256);
    // 最旧的那句已经丢了，再来一次算第一条。
    let again = sieve.handle(300, crate::Input::Event(said(9, "乙", "第0段0句")));
    assert_eq!(again.len(), 1);
}
