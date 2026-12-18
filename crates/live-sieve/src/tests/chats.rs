//! 规则 1（不看的）、2（主播和房管）、3（禁词）、4（表情、空的）、12（不认平台）。

use live_event::{Connection, CountKind, Event};

use super::{chat, config_with, gift, lines, run, said, super_chat, texts, user};
use crate::{Category, Config, Input, Live, Output, Paid, Sieve, Via};

#[test]
fn rule1_enter_follow_share_counts_and_connection_only_count() {
    let events = vec![
        (0, Event::Enter(user(1, "甲"))),
        (1, Event::Follow(user(2, "乙"))),
        (2, Event::Share(user(3, "丙"))),
        (
            3,
            Event::Count {
                kind: CountKind::Watched,
                value: 9,
            },
        ),
        (
            4,
            Event::Connection(Connection::Connected {
                room_id: 1,
                live: None,
            }),
        ),
        (5, Event::Enter(user(4, "丁"))),
    ];
    let (sieve, out) = run(Config::default(), &events, 100_000);
    assert!(out.is_empty(), "{out:?}");
    let s = sieve.stats();
    assert_eq!(
        (s.enters, s.follows, s.shares, s.counts, s.connections),
        (2, 1, 1, 1, 1)
    );
    assert_eq!(sieve.deadline(), None);
}

#[test]
fn rule1_live_start_and_end_go_out_as_they_are() {
    let events = vec![(0, Event::LiveStart), (10, Event::LiveEnd)];
    let (sieve, out) = run(Config::default(), &events, 100_000);
    let lives: Vec<Live> = out
        .iter()
        .filter_map(|(_, o)| match o {
            Output::Live(l) => Some(*l),
            _ => None,
        })
        .collect();
    assert_eq!(lives, [Live::Start, Live::End]);
    assert_eq!(out.len(), 2);
    assert_eq!(sieve.stats().out_live, 2);
}

#[test]
fn rule2_streamer_and_moderator_go_out_directly_without_budget_merging_or_bans() {
    let config = config_with(|c| {
        c.banned = vec!["坏词".into()];
        c.names = vec!["小助".into()];
        c.plain.burst = 1;
    });
    let mut events = Vec::new();
    for i in 0..30u64 {
        let mut streamer = chat(9, "主播坏词", "带坏词的同一句");
        streamer.is_streamer = true;
        events.push((i, Event::Chat(streamer)));
        let mut moderator = chat(8, "房管", "小助 同一句");
        moderator.is_moderator = true;
        moderator.emoticon = i == 0;
        events.push((i, Event::Chat(moderator)));
    }
    let (sieve, out) = run(config, &events, 100_000);
    let got = lines(&out);
    assert_eq!(got.len(), 60);
    for (at, line) in &got {
        assert_eq!(line.via, Via::Free);
        assert!(line.who.streamer || line.who.moderator);
        assert_eq!(*at, line.at, "马上出，不等");
        if line.who.streamer {
            assert_eq!(line.text, "带坏词的同一句");
            assert_eq!(line.who.name, "主播坏词", "主播的昵称也不查禁词");
            assert_eq!(line.category, Category::Plain);
        } else {
            assert_eq!(line.category, Category::Named);
        }
    }
    let s = sieve.stats();
    assert_eq!((s.echo, s.banned, s.emoticon, s.banned_names), (0, 0, 0, 0));
    assert!(super::digests(&out).is_empty(), "不参加刷屏合并");
}

#[test]
fn rule3_banned_chat_is_dropped_ignoring_case() {
    let config = config_with(|c| c.banned = vec!["BadWord".into(), "坏词".into()]);
    let events = vec![
        (0, said(1, "甲", "this is BADWORD here")),
        (1, said(2, "乙", "有坏词😀")),
        (2, said(3, "丙", "干净的一句")),
    ];
    let (sieve, out) = run(config, &events, 100_000);
    assert_eq!(texts(&out), ["干净的一句"]);
    assert_eq!(sieve.stats().banned, 2);
}

#[test]
fn rule3_empty_banned_words_hit_nothing() {
    let config = config_with(|c| c.banned = vec![String::new(), "  ".into()]);
    let events = vec![(0, said(1, "甲", "随便一句"))];
    let (sieve, out) = run(config, &events, 100_000);
    assert_eq!(texts(&out), ["随便一句"]);
    assert_eq!(sieve.stats().banned, 0);
}

#[test]
fn rule3_banned_super_chat_still_goes_out_without_its_text() {
    let config = config_with(|c| c.banned = vec!["坏词".into()]);
    let events = vec![(0, super_chat(1, "甲", "带坏词的留言", 30))];
    let (sieve, out) = run(config, &events, 100_000);
    let got = lines(&out);
    assert_eq!(got.len(), 1);
    let line = got[0].1;
    assert_eq!(line.text, "");
    assert!(line.text_removed);
    assert_eq!(line.who.name, "甲");
    assert!(matches!(
        &line.category,
        Category::Paid { amount, what: Paid::SuperChat } if amount.milli == 30_000
    ));
    assert_eq!(sieve.stats().banned_super_chat_text, 1);
}

#[test]
fn rule3_banned_nickname_is_blanked_and_marked_incomplete() {
    let config = config_with(|c| c.banned = vec!["坏名".into()]);
    let events = vec![
        (0, said(1, "带坏名的人", "说一句正常的")),
        (1, super_chat(2, "坏名二号", "正常的留言", 30)),
        (2, gift(3, "坏名三号", "大礼物", 1, 5_000)),
    ];
    let (sieve, out) = run(config, &events, 100_000);
    let got = lines(&out);
    assert_eq!(got.len(), 3);
    for (_, line) in got {
        assert_eq!(line.who.name, "");
        assert!(line.who.name_incomplete);
        assert!(!line.text_removed);
    }
    assert_eq!(texts(&out)[..2], ["说一句正常的", "正常的留言"]);
    assert_eq!(sieve.stats().banned_names, 3);
}

#[test]
fn rule4_emoticons_and_empty_chats_are_dropped() {
    let mut emoticon = chat(1, "甲", "[表情]");
    emoticon.emoticon = true;
    let events = vec![
        (0, Event::Chat(emoticon)),
        (1, said(2, "乙", "")),
        (2, said(3, "丙", " \u{3000} ")),
        (3, said(4, "丁", "有字")),
    ];
    let (sieve, out) = run(Config::default(), &events, 100_000);
    assert_eq!(texts(&out), ["有字"]);
    let s = sieve.stats();
    assert_eq!((s.emoticon, s.empty), (1, 2));
}

#[test]
fn rule12_the_library_names_no_platform_and_no_program_as_ai() {
    // 拼起来写，免得这个测试自己带着这几个词。
    let forbidden = [
        ["bi", "li"].concat(),
        ["B", "站"].concat(),
        ["mi", "yu"].concat(),
        ["dan", "mu"].concat(),
        ["u", "id"].concat(),
        ["u", "name"].concat(),
        ["gu", "ard"].concat(),
        ["med", "al"].concat(),
    ];
    let sources = [
        include_str!("../lib.rs"),
        include_str!("../sieve.rs"),
        include_str!("../config.rs"),
        include_str!("../types.rs"),
        include_str!("../text.rs"),
        include_str!("../pool.rs"),
        include_str!("../echo.rs"),
        include_str!("../gifts.rs"),
        include_str!("../bucket.rs"),
    ];
    for source in sources {
        let lowered = source.to_lowercase();
        for word in &forbidden {
            assert!(
                !lowered.contains(&word.to_lowercase()),
                "源码里出现了 {word}"
            );
        }
    }
    assert!(Config::default().names.is_empty(), "AI 的叫法只来自配置");
    let mut sieve = Sieve::new(Config::default());
    let out = sieve.handle(0, Input::Event(said(1, "甲", "随便叫一个名字")));
    assert!(matches!(&out[..], [Output::Line(l)] if l.category == Category::Plain));
}

/// 只有标点、符号的弹幕（施工 LV-44 丙）：和空的一样丢、记进「空的」；带一个字的不丢；主播的、醒目留言只有标点也不丢；
/// 六个人发同一个「？」也不出刷屏的摘要。
#[test]
fn rule4_punctuation_only_chats_count_as_empty() {
    let mut streamer = chat(9, "主播", "？？");
    streamer.is_streamer = true;
    let mut events = vec![
        (0, said(1, "甲", "？")),
        (1, said(2, "乙", "。。。")),
        (2, said(3, "丙", " ！？… ")),
        (3, said(4, "丁", "？好")),
        (4, Event::Chat(streamer)),
        (5, super_chat(5, "戊", "？？？", 30)),
    ];
    for n in 0..6 {
        events.push((10 + n, said(100 + n, "观众", "？")));
    }
    let (sieve, out) = run(Config::default(), &events, 100_000);
    assert_eq!(texts(&out)[..2], ["？好", "？？"]);
    assert!(
        lines(&out)
            .iter()
            .any(|(_, line)| matches!(line.category, Category::Paid { .. })),
        "the paid one stays"
    );
    assert!(super::digests(&out).is_empty(), "no digest of a lone ？");
    let s = sieve.stats();
    assert_eq!((s.empty, s.echo, s.out_echo), (9, 0, 0));
}
