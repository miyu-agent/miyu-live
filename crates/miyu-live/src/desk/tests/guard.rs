//! 施工 LV-41 丙、丁、戊：等判的排满了丢最早排着的（不挡后面的、记 `late`）；一次判断崩了当判不了、后面的照常交；
//! 交给引擎的每一条带 `msg`、`external`（和记进会话时的一样）；引擎的 `round` 带 `seqs` 时判官的 `Turn.to` 是那几条的
//! 发的人（看「续聊」成立没有），不带的是空的；`dropped` 认得、不改什么。

use std::time::Duration;

use serde_json::{Value, json};

use super::court::{court, court_with, named, plain, wait_for};
use crate::bench::{BENCH_MAX, JOBS_MAX};
use crate::desk::Signal;
use crate::judge::Referee;
use crate::lines::{Entry, Kind};
use crate::reply::Rules;

/// 判官的回答都扣着、4 个在路上；再来 17 条：前 16 条排着，第 17 条进来时最早排着的那一条（序号 14）被丢，`late` 是
/// 1，后台日志记一条 `late`。放开以后别的照先后交，序号 14 没问过判官、也没交。
#[test]
fn the_oldest_waiting_line_makes_way_when_the_queue_is_full() {
    let court = court(
        "desk-guard-late",
        Rules::default(),
        Referee::load().unwrap(),
    );
    court
        .script
        .hold_all
        .store(true, std::sync::atomic::Ordering::SeqCst);
    for n in 0..4 {
        court.push(plain(1001 + n, &format!("在路上{n}")));
    }
    court.hold.wait_inside(BENCH_MAX, Duration::from_secs(5));
    for n in 0..17 {
        court.push(plain(2001 + n, &format!("排着{n}")));
    }
    wait_for("21 recorded", || court.recorded() == 21);
    wait_for("one late", || court.watch.lock().unwrap().replies.late == 1);
    assert_eq!(JOBS_MAX, 16);
    court.hold.release_all();
    let want: Vec<u64> = (10..=30).filter(|seq| *seq != 14).collect();
    wait_for("20 writes", || court.written().len() == 20);
    assert_eq!(court.written(), want);
    let asked: Vec<String> = court
        .sent("model.call")
        .iter()
        .map(|params| {
            params["messages"][1]["text"]
                .as_str()
                .unwrap_or_default()
                .to_string()
        })
        .collect();
    assert_eq!(asked.len(), 20);
    assert!(
        asked.iter().all(|text| !text.contains("[c] row 14")),
        "14 was never asked"
    );
    let log = std::fs::read_to_string(court.dir.path().join(crate::eventlog::FILE)).unwrap();
    let late: Vec<Value> = log
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["kind"] == "late")
        .collect();
    assert_eq!(late.len(), 1, "{log}");
    assert_eq!(late[0]["seq"], 14);
}

/// 上限在测试里能改：上限 1、2 个在路上（另外 2 个线程闲着也拿不到，判官扣着）……这里用上限 1：4 个在路上以后再来 3
/// 条，排着的只留最后一条，丢了两条；点名的照样丢（规矩说点名的也先判时它也排队）。
#[test]
fn the_limit_can_be_changed_and_named_lines_are_dropped_too() {
    let rules = Rules {
        named: true,
        ..Rules::default()
    };
    let court = court_with(
        "desk-guard-limit",
        rules,
        Referee::load().unwrap(),
        |desk| desk.queue_limit(1),
    );
    court
        .script
        .hold_all
        .store(true, std::sync::atomic::Ordering::SeqCst);
    // 排队的上限是 1：前一条还没被问判官的线程拿走就来下一条，前一条会被挤掉。一条一条等它在路上了再来。
    for n in 0..BENCH_MAX {
        let id = 1001 + u64::try_from(n).unwrap();
        court.push(plain(id, &format!("在路上{n}")));
        court.hold.wait_inside(n + 1, Duration::from_secs(5));
    }
    court.push(named(2001, "小助手一"));
    court.push(plain(2002, "二"));
    court.push(plain(2003, "三"));
    wait_for("two late", || court.watch.lock().unwrap().replies.late == 2);
    court.hold.release_all();
    wait_for("five writes", || court.written().len() == 5);
    assert_eq!(court.written(), [10, 11, 12, 13, 16]);
}

/// 一次判断崩了（测试注入）：点名的那一条照接，不点名的不接，后面的照常判、照先后交；后台日志各记一条 `judge`，
/// `decided` 写判不了的原因；线程没有因此少掉（后面的还在判）。
#[test]
fn a_panicking_judge_is_unjudged_and_the_rest_go_on() {
    let rules = Rules {
        named: true,
        ..Rules::default()
    };
    let court = court_with(
        "desk-guard-panic",
        rules,
        Referee::load().unwrap(),
        |desk| {
            desk.explode(10);
            desk.explode(11);
            desk
        },
    );
    court.push(named(1001, "小助手在吗"));
    court.push(plain(1002, "在吗"));
    court.push(plain(1003, "主播好"));
    wait_for("three verdicts", || court.judged() == 3);
    wait_for("two writes", || court.written().len() == 2);
    assert_eq!(court.written(), [10, 12]);
    let log = std::fs::read_to_string(court.dir.path().join(crate::eventlog::FILE)).unwrap();
    let lines: Vec<Value> = log
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .collect();
    let blown: Vec<&Value> = lines
        .iter()
        .filter(|line| line["kind"] == "judge")
        .collect();
    assert_eq!(blown.len(), 2, "{log}");
    assert!(blown.iter().all(|line| line["panicked"] == true));
    let unjudged: Vec<&Value> = lines
        .iter()
        .filter(|line| line["kind"] == "decided" && line["unjudged"] == "refused: panicked")
        .collect();
    assert_eq!(unjudged.len(), 2, "{log}");
    court.push(plain(1004, "再来一条"));
    wait_for("the next write", || court.written() == [10, 12, 13]);
    assert!(court.probe.workers() >= 1);
}

/// 交给引擎的每一条（普通的、付费的、主播的、摘要）都带 `msg`、`external`，和这一条记进会话时的 `venue.msg`、
/// `as.external` 一样；别的格不变。
#[test]
fn every_write_carries_the_msg_and_the_external() {
    let rules = Rules {
        judge: crate::reply::Judge::All,
        ..Rules::default()
    };
    let court = court("desk-guard-msg", rules, Referee::load().unwrap());
    court.push(plain(1001, "普通的"));
    court.push(Entry {
        kind: Kind::Paid,
        judged: false,
        words: vec!["样本观众1002".into()],
        ..plain(1002, "(gift: 小花花 x1, 5 yuan)")
    });
    court.push(Entry {
        external: "live:owner".into(),
        judged: false,
        ..plain(2001, "欢迎")
    });
    court.push(Entry {
        external: "live:audience".into(),
        name: "audience".into(),
        ..plain(0, "(6 people said: 来了)")
    });
    wait_for("four writes", || court.written().len() == 4);
    let sends = court.sent("session.send");
    for (write, send) in court.writes().iter().zip(&sends) {
        assert_eq!(write["msg"], send["venue"]["msg"], "{write}");
        assert_eq!(write["external"], send["as"]["external"], "{write}");
        assert!(write["msg"].is_string());
    }
    assert_eq!(court.writes()[1]["words"], json!(["样本观众1002"]));
    assert_eq!(court.writes()[2]["external"], "live:owner");
    assert_eq!(court.writes()[3]["external"], "live:audience");
}

/// 引擎推来的一轮：开始说、说完都在此刻。
fn spoke(court: &super::court::Court, round: u64, seqs: Option<&[u64]>) {
    let now = 1_700_000_000_000_u64;
    let mut started = json!({"kind": "round", "round": round, "state": "started", "at": now});
    if let Some(seqs) = seqs {
        started["seqs"] = json!(seqs);
    }
    court.inbox.signal(Signal::Engine(vec![
        started,
        json!({"kind": "saying", "round": round, "id": round, "at": now}),
        json!({"kind": "said", "round": round, "id": round, "at": now}),
        json!({"kind": "dropped", "seq": 99, "why": "full"}),
    ]));
}

/// 这一条 `decided` 里成立的条件。
fn kinds(court: &super::court::Court, seq: u64) -> Vec<String> {
    court
        .decided()
        .iter()
        .find(|line| line["seq"] == seq)
        .map(|line| {
            line["conditions"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|hit| hit["kind"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// `round` 带了 `seqs`：那几条的发的人进 `Turn.to`，他接着说的下一条「续聊」成立；不带 `seqs` 的轮是空的，只有「刚说
/// 过话」。两种都夹着一条 `dropped`，什么都不改。
#[test]
fn seqs_on_a_round_fill_turn_to() {
    let court = court(
        "desk-guard-seqs",
        Rules::default(),
        Referee::load().unwrap(),
    );
    court.push(plain(1001, "第一条"));
    wait_for("the first", || court.written() == [10]);
    spoke(&court, 1, Some(&[10]));
    court.push(plain(1001, "我接着说"));
    wait_for("the second", || court.written() == [10, 11]);
    let second = kinds(&court, 11);
    assert!(second.contains(&"continuation".to_string()), "{second:?}");

    let plain_round = court_with(
        "desk-guard-noseqs",
        Rules::default(),
        Referee::load().unwrap(),
        |desk| desk,
    );
    plain_round.push(plain(1001, "第一条"));
    wait_for("the first", || plain_round.written() == [10]);
    spoke(&plain_round, 1, None);
    plain_round.push(plain(1001, "我接着说"));
    wait_for("the second", || plain_round.written() == [10, 11]);
    assert_eq!(kinds(&plain_round, 11), ["after_speaking"]);
}

/// 小礼物的摘要（施工 LV-48 甲）：前面的普通弹幕还扣在判官那里时，摘要照样记进会话以后马上告诉引擎，`kind` 是 `paid`、
/// `words` 是空的，不问判官；放开以后普通的才交。
#[test]
fn small_gift_digests_go_out_at_once_as_paid() {
    let court = court(
        "desk-guard-digest",
        Rules::default(),
        Referee::load().unwrap(),
    );
    court.script.held.lock().unwrap().insert(10);
    court.push(plain(1001, "主播唱首歌吧"));
    court.hold.wait_inside(1, Duration::from_secs(5));
    let digest = crate::lines::entry(&live_sieve::Output::Digest(
        live_sieve::Digest::SmallGifts {
            names: vec!["样本观众甲".into(), "样本观众乙".into()],
            people: 2,
            count: 3,
            total: live_event::Yuan::from_milli(300),
        },
    ))
    .unwrap();
    court.push(digest);
    wait_for("the digest", || court.written() == [11]);
    let write = &court.writes()[0];
    assert_eq!(write["kind"], "paid");
    assert_eq!(write["words"], json!([]));
    assert_eq!(write["external"], "live:audience");
    assert_eq!(
        court.sent("model.call").len(),
        1,
        "the digest is not judged"
    );
    court.hold.release("10");
    wait_for("the held one", || court.written() == [11, 10]);
}
