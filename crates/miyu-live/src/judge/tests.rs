//! 判官纯的那一半（施工 LV-31 验收第 1 到 5 条）：装载、出厂参数、一批的事实和条件、请求、读回答和算分、判不了。期望值
//! 照施工单和 `miyu-chat` 的公式手算，写到两位小数。

use miyu_chat::{Kind, Params, Route, Unreadable};
use miyu_kernel::id::ContentHash;

use super::{
    Batch, DEFAULTS, LoadError, Referee, Row, TEXTS, Turn, Unjudged, Weighed, defaults_file,
};

/// 此刻（Unix 毫秒）。
const NOW: u64 = 1_700_000_100_000;
/// 一秒。
const S: u64 = 1000;
/// 编的直播间。
const VENUE: &str = "live:90001";

/// 两位小数。
fn two(value: f64) -> String {
    format!("{value:.2}")
}

fn referee() -> Referee {
    Referee::load().unwrap()
}

fn row(seq: u64, sender: &str, named: bool, hollow: bool) -> Row {
    Row {
        seq,
        sender: sender.to_string(),
        named,
        hollow,
    }
}

fn turn(began: u64, ended: u64, to: &[&str]) -> Turn {
    Turn {
        began,
        ended,
        to: to.iter().map(ToString::to_string).collect(),
    }
}

fn weigh(rows: &[Row], turns: &[Turn]) -> Weighed {
    referee()
        .weigh(&Batch {
            venue: VENUE,
            rows,
            turns,
            now: NOW,
        })
        .unwrap()
}

/// 成立了的条件：种类和两位小数的加分。
fn hits(weighed: &Weighed) -> Vec<(Kind, String)> {
    weighed
        .conditions
        .hits
        .iter()
        .map(|hit| (hit.kind, two(hit.bonus)))
        .collect()
}

/// 一批普通弹幕：两行，都没有点名。
fn plain() -> Vec<Row> {
    vec![
        row(11, "live:u1", false, false),
        row(12, "live:u2", false, false),
    ]
}

/// 判官的回答：五维都是 `dims`，`should_reply` 照 `yes`。
fn answer(dims: u8, yes: bool) -> String {
    format!(
        r#"{{"relevance": {dims}, "willingness": {dims}, "social": {dims}, "timing": {dims}, "continuity": {dims}, "should_reply": {yes}, "to_bot": false, "substance": true, "severity": 0, "reason": "观众在问问题"}}"#
    )
}

#[test]
fn the_shipped_texts_and_defaults_load() {
    let referee = referee();
    assert_eq!(referee.params().judge.records, 20);
    assert!(referee.params().judge.persona);
    assert_eq!(referee.params().judge.model, None);
}

/// 十六份原文一个字不许改：钉住每份的字节数，`reply.txt`、`system.txt`、`answer.txt` 再钉 SHA-256（`reply.txt` 是施工
/// LV-44 甲换过的那一份）。
#[test]
fn the_judge_texts_are_pinned() {
    let sizes = [
        ("system.txt", 438),
        ("persona-open.txt", 10),
        ("persona-close.txt", 11),
        ("reply.txt", 2332),
        ("moderation-only.txt", 171),
        ("violations.txt", 54),
        ("answer.txt", 352),
        ("records-open.txt", 15),
        ("records-close.txt", 16),
        ("current-open.txt", 19),
        ("current-close.txt", 20),
        ("decoded-open.txt", 17),
        ("decoded-close.txt", 18),
        ("answering-open.txt", 152),
        ("answering-line.txt", 17),
        ("answering-close.txt", 24),
    ];
    for ((name, text), (want, size)) in TEXTS.iter().zip(sizes) {
        assert_eq!(*name, want);
        assert_eq!(text.len(), size, "{name}");
    }
    let hashes = [
        (
            "reply.txt",
            "0275241d0380e487b0ae9e996fa6bc61d8d966533fee57d0cb97821c612a8ca9",
        ),
        (
            "system.txt",
            "6125c414c5792619d347cb37e91f4261bf11887f4f1fdfc230426af7c8ccd02c",
        ),
        (
            "answer.txt",
            "dd307569a052a1c7384f8ef36039271ff425ef822282b6ecd8aa3a2e33a091c2",
        ),
    ];
    for (name, hash) in hashes {
        let (_, text) = TEXTS.iter().find(|(file, _)| *file == name).unwrap();
        assert_eq!(ContentHash::of(text.as_bytes()).hex(), hash, "{name}");
    }
}

/// `reply.txt` 和施工单 LV-44 甲节的引文（那一节唯一的 `text` 代码块）一字不差，末尾一个换行：施工单和原文同一个提交，
/// 改一边这里就红。
#[test]
fn the_reply_text_is_verbatim_from_lv44() {
    let order = include_str!("../../../../docs/construction/LV-44-判官只拦坏的和字幕断行.md");
    let (_, rest) = order.split_once("\n```text\n").unwrap();
    let (quoted, _) = rest.split_once("\n```\n").unwrap();
    let (_, reply) = TEXTS.iter().find(|(file, _)| *file == "reply.txt").unwrap();
    assert_eq!(*reply, format!("{quoted}\n"));
    assert!(
        !reply.contains("lone punctuation"),
        "the old reason 2 is gone"
    );
}

/// 出厂文件和 im 那一份只差七项：钉住这七项的值、五张表各有多少项（im 那一份升级以后由人来对）。
#[test]
fn the_defaults_differ_from_im_in_seven_items() {
    let values = Params::values(&defaults_file(DEFAULTS)).unwrap();
    for (table, count) in [
        ("inbound", 4),
        ("chatty", 34),
        ("dispatch", 1),
        ("judge", 8),
        ("outbound", 19),
    ] {
        let prefix = format!("{table}.");
        let found = values
            .iter()
            .filter(|(key, _)| key.starts_with(&prefix))
            .count();
        assert_eq!(found, count, "[{table}]");
    }
    assert_eq!(values.len(), 66);
    let value = |key: &str| {
        let (_, value) = values.iter().find(|(name, _)| *name == key).unwrap();
        format!("{value:?}")
    };
    assert_eq!(value("chatty.restraint"), "Bool(false)");
    assert_eq!(value("chatty.group_restraint"), "Bool(false)");
    assert_eq!(value("chatty.sample"), "Bool(true)");
    assert_eq!(value("chatty.sample_rate"), "Int(1000)");
    assert_eq!(value("judge.retries"), "Int(0)");
    let judge = &referee().params.judge;
    assert_eq!(
        (judge.attempt_timeout, judge.timeout, judge.retries),
        (10_000, 12_000, 0)
    );
}

/// 出厂文件少一项、类型不对，`Params::read` 都整份不收，装载交回问题，不悄悄退回。
#[test]
fn broken_defaults_do_not_load() {
    let missing = DEFAULTS.replace("restraint_k = 2.5", "");
    let wrong = DEFAULTS.replace("\nrestraint = false ", "\nrestraint = \"no\" ");
    for (case, text, key) in [
        ("missing", missing, "chatty.restraint_k"),
        ("wrong type", wrong, "chatty.restraint"),
    ] {
        assert_ne!(text, DEFAULTS, "{case}");
        let Err(LoadError::Params(problems)) = Referee::build(&TEXTS, &text) else {
            panic!("{case} loaded");
        };
        eprintln!("{case}: {problems:?}");
        assert!(
            problems
                .iter()
                .any(|problem| problem.key.as_deref() == Some(key)
                    && format!("{:?}", problem.code) == "WrongType"),
            "{case}: {problems:?}"
        );
    }
}

/// 没有点名的一批：每一批都抽中，走 `Judge`；发的人取最后一行，序号取最后一行的。
#[test]
fn a_plain_batch_is_sampled_and_judged() {
    let weighed = weigh(&plain(), &[]);
    assert_eq!(hits(&weighed), [(Kind::Sampled, two(0.0))]);
    assert_eq!(weighed.route, Route::Judge);
    assert_eq!(weighed.facts.said.sender.as_str(), "live:u2");
    assert_eq!(weighed.facts.msg.get(), 12);
    assert_eq!(weighed.facts.venue.as_str(), VENUE);
    assert!(!weighed.facts.said.addressed);
    assert_eq!(weighed.seqs, [11, 12]);
}

/// 有点名的一批：冲 AI 来，加出厂的 0.15，照样走 `Judge`；发的人取点名的最后一行。只叫了名字的加 0。
#[test]
fn a_named_batch_is_direct() {
    let rows = [
        row(11, "live:u1", true, false),
        row(12, "live:u2", true, true),
        row(13, "live:u3", false, false),
    ];
    let weighed = weigh(&rows, &[]);
    assert_eq!(hits(&weighed), [(Kind::Direct, two(0.15))]);
    assert_eq!(weighed.route, Route::Judge);
    assert_eq!(weighed.facts.said.sender.as_str(), "live:u2");
    assert_eq!(weighed.facts.msg.get(), 13);
    assert!(!weighed.facts.hollow, "one named row said something");

    let hollow = [
        row(11, "live:u1", true, true),
        row(12, "live:u2", true, true),
    ];
    let weighed = weigh(&hollow, &[]);
    assert!(weighed.facts.hollow);
    assert_eq!(hits(&weighed), [(Kind::Direct, two(0.0))]);
}

/// 续聊从上一轮开始说的时刻算、刚说过话从说完的时刻算，窗口都是 30 秒（正好 30 秒的不算）；30 秒以后只剩抽中。
#[test]
fn continuation_and_after_speaking_hold_for_thirty_seconds() {
    let mine = [row(11, "live:u1", false, false)];
    let other = [row(11, "live:u2", false, false)];
    let fresh = [turn(NOW - 25 * S, NOW - 20 * S, &["live:u1"])];
    assert_eq!(
        hits(&weigh(&mine, &fresh)),
        [
            (Kind::Continuation, two(0.05)),
            (Kind::AfterSpeaking, two(0.05))
        ]
    );
    assert_eq!(
        hits(&weigh(&other, &fresh)),
        [(Kind::AfterSpeaking, two(0.05))]
    );
    let long = [turn(NOW - 31 * S, NOW - 10 * S, &["live:u1"])];
    assert_eq!(
        hits(&weigh(&mine, &long)),
        [(Kind::AfterSpeaking, two(0.05))]
    );
    for old in [
        turn(NOW - 40 * S, NOW - 31 * S, &["live:u1"]),
        turn(NOW - 30 * S, NOW - 30 * S, &["live:u1"]),
    ] {
        assert_eq!(hits(&weigh(&mine, &[old])), [(Kind::Sampled, two(0.0))]);
    }
}

#[test]
fn a_bad_batch_is_refused() {
    fn batch<'a>(rows: &'a [Row], turns: &'a [Turn]) -> Batch<'a> {
        Batch {
            venue: VENUE,
            rows,
            turns,
            now: NOW,
        }
    }
    let referee = referee();
    assert_eq!(referee.weigh(&batch(&[], &[])), Err(super::BadBatch::Empty));
    let zero = [row(0, "live:u1", false, false)];
    assert_eq!(
        referee.weigh(&batch(&zero, &[])),
        Err(super::BadBatch::Row(0))
    );
    let nobody = [plain()[0].clone(), row(12, "", false, false)];
    assert_eq!(
        referee.weigh(&batch(&nobody, &[])),
        Err(super::BadBatch::Row(1))
    );
    let to = [turn(NOW, NOW, &[""])];
    assert_eq!(
        referee.weigh(&batch(&plain(), &to)),
        Err(super::BadBatch::Turn(0))
    );
}

/// system 依次是 `system.txt`、人格三段（有的话）、`reply.txt`、`violations.txt`、`answer.txt`；user 是记录和这一批，
/// 标签是 `<chat-records>`、`<current-messages>`。
#[test]
fn the_request_is_made_of_the_live_texts() {
    let referee = referee();
    let text = |name: &str| TEXTS.iter().find(|(file, _)| *file == name).unwrap().1;
    let messages = referee.messages(
        Some("A cheerful voice.".to_string()),
        "[10:00] a: hi\n".to_string(),
        "[10:01] b: one\n[10:01] c: two".to_string(),
    );
    assert_eq!(messages.len(), 2);
    let system = [
        text("system.txt"),
        text("persona-open.txt"),
        "A cheerful voice.\n",
        text("persona-close.txt"),
        text("reply.txt"),
        text("violations.txt"),
        text("answer.txt"),
    ]
    .concat();
    assert_eq!(messages[0].role, miyu_chat::JudgeRole::System);
    assert_eq!(messages[0].text, system);
    let user = "<chat-records>\n[10:00] a: hi\n</chat-records>\n<current-messages>\n[10:01] b: one\n[10:01] c: two\n</current-messages>\n";
    assert_eq!(messages[1].role, miyu_chat::JudgeRole::User);
    assert_eq!(messages[1].text, user);

    let bare = referee.messages(None, String::new(), "x".to_string());
    let system = [
        text("system.txt"),
        text("reply.txt"),
        text("violations.txt"),
        text("answer.txt"),
    ]
    .concat();
    assert_eq!(bare[0].text, system);
    assert!(!bare[0].text.contains("<persona>"));
}

/// 算分照 `miyu-chat`：五维 7、该接 → raw 0.70、total 0.90、门槛 0.80、接；五维 4、不该接 → 不接；该接但五维 5 →
/// total 0.70、不接。
#[test]
fn scores_follow_the_formula() {
    let referee = referee();
    let weighed = weigh(&plain(), &[]);
    let settle = |dims, yes| {
        let judgement = referee.read(&answer(dims, yes)).unwrap();
        referee.settle(&weighed, Ok(judgement))
    };
    let outcome = settle(7, true);
    let score = outcome.judged.as_ref().unwrap().score;
    assert_eq!(
        [
            score.raw,
            score.adjust,
            score.bonus,
            score.lift,
            score.threshold,
            score.total
        ]
        .map(two),
        ["0.70", "0.20", "0.00", "0.00", "0.80", "0.90"].map(String::from)
    );
    assert!(outcome.speak);
    assert!(score.reply);
    let judgement = &outcome.judged.as_ref().unwrap().judgement;
    assert_eq!(judgement.should_reply, Some(true));
    assert_eq!(judgement.substance, Some(true));
    assert!(!judgement.to_bot);
    assert_eq!(judgement.reason, "观众在问问题");

    let outcome = settle(4, false);
    let score = outcome.judged.as_ref().unwrap().score;
    assert_eq!(
        (two(score.raw), two(score.total)),
        ("0.40".into(), "0.20".into())
    );
    assert!(!outcome.speak);

    let outcome = settle(5, true);
    let score = outcome.judged.as_ref().unwrap().score;
    assert_eq!(two(score.total), "0.70");
    assert!(!outcome.speak);
}

/// 冷静关着：最近说过五轮（最后一轮 12 秒前说完，成立「刚说过话」），门槛还是 0.80。开着的话近期发言量约 4.31，门槛会
/// 抬 0.29 到 1.09，这一批就不接了。
#[test]
fn restraint_is_off() {
    let referee = referee();
    let turns: Vec<Turn> = [60, 50, 40, 30, 15]
        .iter()
        .map(|ago| turn(NOW - ago * S, NOW - ago * S + 3 * S, &["live:u9"]))
        .collect();
    let weighed = weigh(&plain(), &turns);
    assert_eq!(hits(&weighed), [(Kind::AfterSpeaking, two(0.05))]);
    let judgement = referee.read(&answer(7, true)).unwrap();
    let outcome = referee.settle(&weighed, Ok(judgement));
    let score = outcome.judged.unwrap().score;
    assert_eq!(
        (two(score.lift), two(score.threshold), two(score.total)),
        ("0.00".into(), "0.80".into(), "0.95".into())
    );
    assert!(outcome.speak);
}

/// 回答包在代码块里、前后有别的字的读得出；不是 JSON 的读不出。
#[test]
fn answers_are_read_loosely() {
    let referee = referee();
    let wrapped = format!(
        "Here you go:\n```json\n{}\n```\nThat is all.",
        answer(6, true)
    );
    let judgement = referee.read(&wrapped).unwrap();
    assert_eq!(judgement.scores.map(two), ["6.00"; 5].map(String::from));
    assert_eq!(
        referee.read("They should probably answer."),
        Err(Unreadable::NoObject)
    );
}

/// 判不了（读不出、超时、核心拒了）：这一批有点名的照接，没有的不接。
#[test]
fn unjudged_batches_speak_only_when_named() {
    let referee = referee();
    let named = weigh(&[row(11, "live:u1", true, false)], &[]);
    let plain = weigh(&plain(), &[]);
    for why in [
        Unjudged::Unreadable(Unreadable::NoObject),
        Unjudged::Timeout,
        Unjudged::Refused("no_model".to_string()),
    ] {
        assert!(referee.settle(&named, Err(why.clone())).speak, "{why:?}");
        assert!(!referee.settle(&plain, Err(why.clone())).speak, "{why:?}");
    }
    let mut commit = plain.clone();
    commit.route = Route::Commit;
    assert!(referee.settle(&commit, Err(Unjudged::NotAsked)).speak);
    assert!(!referee.settle(&plain, Err(Unjudged::NotAsked)).speak);
}
