//! 规则 8（醒目留言、上舰不占预算）、9（叫了名字的）、10（普通弹幕的预算和候选池）。

use live_event::Event;

use super::{badge, chat, config_with, lines, membership, run, said, super_chat, texts};
use crate::{Category, Config, Paid, Via};

#[test]
fn rule8_super_chats_and_memberships_go_out_at_once_without_budget() {
    let config = config_with(|c| {
        c.plain.burst = 0;
        c.named.burst = 0;
    });
    let mut events = Vec::new();
    for i in 0..40u64 {
        events.push((i, super_chat(i + 1, "甲", "谢谢", 30)));
        events.push((i, membership(i + 100, "乙")));
    }
    let (sieve, out) = run(config, &events, 100_000);
    let got = lines(&out);
    assert_eq!(got.len(), 80);
    for (at, line) in &got {
        assert_eq!(*at, line.at);
        assert_eq!(line.via, Via::Free);
        assert!(matches!(line.category, Category::Paid { .. }));
    }
    assert!(got.iter().any(|(_, l)| matches!(
        l.category,
        Category::Paid {
            what: Paid::Membership { months: 1, .. },
            ..
        }
    )));
    assert_eq!(sieve.stats().out_paid, 80);
}

#[test]
fn rule9_named_has_its_own_budget() {
    let config = config_with(|c| {
        c.names = vec!["小助".into(), "Helper".into()];
        c.plain.burst = 0;
    });
    let events: Vec<(u64, Event)> = (0..5u64)
        .map(|i| (i, said(i + 1, "观众", &format!("HELPER 第{i}个问题"))))
        .collect();
    let (sieve, out) = run(config, &events, 1_000_000);
    let got = lines(&out);
    // 攒着的 3 条马上出，另外 2 条在池里等令牌：每分钟 10 条，6 秒回来一个，放分数一样里新的那条；旧的那条
    // 等到 10 秒过期（普通的预算是 0，帮不上）。
    let at: Vec<u64> = got.iter().map(|(at, _)| *at).collect();
    assert_eq!(at, [0, 1, 2, 6_000]);
    assert_eq!(got[3].1.text, "HELPER 第4个问题");
    assert_eq!(sieve.stats().pool_expired, 1);
    assert!(got.iter().all(|(_, l)| l.category == Category::Named));
    assert!(got.iter().all(|(_, l)| l.via == Via::Named));
}

#[test]
fn rule9_named_without_its_token_waits_in_the_pool_ahead_of_plain_and_can_use_a_plain_token() {
    let config = config_with(|c| {
        c.names = vec!["小助".into()];
        c.named.burst = 0;
        c.plain.burst = 1;
    });
    let events = vec![
        (0, said(1, "甲", "第一句普通的")),
        (1, said(2, "乙", "这首歌叫什么？")),
        (2, said(3, "丙", "小助你好")),
    ];
    let (_, out) = run(config, &events, 1_000_000);
    let got = lines(&out);
    assert_eq!(texts(&out), ["第一句普通的", "小助你好", "这首歌叫什么？"]);
    // 普通的令牌 3 秒回来一个：先放叫了名字的（分数加一大截），再放问题。
    assert_eq!(got[1].0, 3_000);
    assert_eq!(got[1].1.via, Via::Plain);
    assert_eq!(got[1].1.category, Category::Named);
    assert_eq!(got[2].0, 6_000);
}

#[test]
fn rule10_plain_budget_bursts_then_one_every_three_seconds() {
    let events: Vec<(u64, Event)> = (0..7u64)
        .map(|i| (i, said(i + 1, "观众", &format!("第{i}句"))))
        .collect();
    let (sieve, out) = run(Config::default(), &events, 1_000_000);
    let at: Vec<u64> = lines(&out).iter().map(|(at, _)| *at).collect();
    assert_eq!(at, [0, 1, 2, 3, 4, 3_000, 6_000]);
    assert!(lines(&out).iter().all(|(_, l)| l.via == Via::Plain));
    assert_eq!(sieve.stats().pool_expired, 0);
}

#[test]
fn rule10_pool_waits_at_most_ten_seconds() {
    let config = config_with(|c| {
        c.plain.burst = 1;
        c.plain.per_minute = 1;
    });
    let events = vec![(0, said(1, "甲", "占掉令牌")), (1, said(2, "乙", "等不到"))];
    let (sieve, out) = run(config, &events, 1_000_000);
    assert_eq!(texts(&out), ["占掉令牌"]);
    assert_eq!(sieve.stats().pool_expired, 1);
    assert_eq!(sieve.deadline(), None);
}

#[test]
fn rule10_pool_picks_by_score_and_pushes_out_the_lowest_when_full() {
    let config = config_with(|c| {
        c.plain.burst = 1;
        c.pool_size = 2;
    });
    let mut fan = chat(5, "戊", "今天的歌真好听");
    fan.badge = Some(badge(8, true));
    let mut other_room = chat(6, "己", "另一个直播间的牌子");
    other_room.badge = Some(badge(20, false));
    let events = vec![
        (0, said(1, "甲", "占掉令牌")),
        (1, said(2, "乙", "嗯")),
        (2, said(3, "丙", "这首歌叫什么")),
        (3, Event::Chat(other_room)),
        (4, Event::Chat(fan)),
    ];
    let (sieve, out) = run(config, &events, 1_000_000);
    // 池里 2 条：来了别的直播间的牌子（0），挤掉「嗯」（-5）；再来了这个直播间 8 级的牌子（+8），挤掉别的直播间的（0）。
    assert_eq!(texts(&out), ["占掉令牌", "这首歌叫什么", "今天的歌真好听"]);
    let s = sieve.stats();
    assert_eq!(s.pool_full, 2);
    assert_eq!(s.pool_expired, 0);
}

#[test]
fn rule10_member_and_question_words_score() {
    let config = config_with(|c| {
        c.plain.burst = 1;
        c.pool_size = 2;
    });
    let mut member = chat(4, "丁", "舰长来报到");
    member.member = Some(live_event::MemberTier::Captain);
    let events = vec![
        (0, said(1, "甲", "占掉令牌")),
        (1, said(2, "乙", "随便说一句")),
        (2, Event::Chat(member)),
        (3, said(3, "丙", "这个是不是新歌")),
    ];
    let (_, out) = run(config, &events, 1_000_000);
    assert_eq!(texts(&out), ["占掉令牌", "这个是不是新歌", "舰长来报到"]);
}
