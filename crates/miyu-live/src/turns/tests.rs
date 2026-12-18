//! 引擎推来的事件拼成最近的几轮：开始说、说完的时刻，没说话的轮不记，回的是谁一律是空的，只留最近几轮。

use serde_json::json;

use super::{SENDERS_MAX, Senders, TURNS_MAX, Turns};
use crate::judge::Turn;

fn turn(began: u64, ended: u64) -> Turn {
    Turn {
        began,
        ended,
        to: Vec::new(),
    }
}

/// 一轮两句：开始的时刻是第一句的 `saying`，说完的时刻是最后一句的 `said`；没有 `at` 的用收到时的时刻。还没说完的，
/// 说完的时刻写开始的时刻。
#[test]
fn a_round_runs_from_the_first_saying_to_the_last_said() {
    let mut turns = Turns::default();
    let none = Senders::default();
    turns.note(
        &json!({"kind": "round", "round": 1, "state": "started", "at": 900}),
        900,
        &none,
    );
    turns.note(
        &json!({"kind": "saying", "round": 1, "id": 1, "at": 1_000}),
        1_000,
        &none,
    );
    assert_eq!(turns.list(), [turn(1_000, 1_000)]);
    turns.note(
        &json!({"kind": "said", "round": 1, "id": 1, "at": 3_000}),
        3_000,
        &none,
    );
    turns.note(
        &json!({"kind": "saying", "round": 1, "id": 2}),
        3_100,
        &none,
    );
    turns.note(&json!({"kind": "said", "round": 1, "id": 2}), 5_000, &none);
    turns.note(
        &json!({"kind": "round", "round": 1, "state": "ended", "at": 5_000}),
        5_000,
        &none,
    );
    assert_eq!(turns.list(), [turn(1_000, 5_000)]);
}

/// 一句都没说的轮（只有开始、`silent`）不记；缺轮号、认不得的事件不看。
#[test]
fn a_silent_round_is_not_a_turn() {
    let mut turns = Turns::default();
    let none = Senders::default();
    turns.note(
        &json!({"kind": "round", "round": 2, "state": "started", "at": 1}),
        1,
        &none,
    );
    turns.note(
        &json!({"kind": "round", "round": 2, "state": "silent", "at": 2}),
        2,
        &none,
    );
    turns.note(&json!({"kind": "saying", "id": 1, "at": 3}), 3, &none);
    turns.note(
        &json!({"kind": "heard", "round": 3, "text": "样本", "at": 4}),
        4,
        &none,
    );
    assert_eq!(turns.list(), Vec::<Turn>::new());
}

/// 只留最近的几轮，照先后。
#[test]
fn only_the_latest_rounds_are_kept() {
    let mut turns = Turns::default();
    let none = Senders::default();
    let rounds = u64::try_from(TURNS_MAX).unwrap() + 3;
    for round in 1..=rounds {
        let at = round * 10_000;
        turns.note(
            &json!({"kind": "saying", "round": round, "id": 1, "at": at}),
            at,
            &none,
        );
        turns.note(
            &json!({"kind": "said", "round": round, "id": 1, "at": at + 2_000}),
            at + 2_000,
            &none,
        );
    }
    let list = turns.list();
    assert_eq!(list.len(), TURNS_MAX);
    assert_eq!(list[0], turn(40_000, 42_000));
    assert_eq!(
        list.last(),
        Some(&turn(rounds * 10_000, rounds * 10_000 + 2_000))
    );
}

/// 引擎的 `round` 带了 `seqs`（施工 LV-41 戊）：照序号到人的对照换成发的人，同一个人只记一次，找不到的序号不猜；带的
/// `seqs` 可以早于这一轮开始说。没带 `seqs` 的轮是空的。
#[test]
fn seqs_on_a_round_tell_who_it_answered() {
    let mut senders = Senders::default();
    senders.remember(10, "live:u1001");
    senders.remember(11, "live:u1002");
    senders.remember(12, "live:u1001");
    let mut turns = Turns::default();
    turns.note(
        &json!({"kind": "round", "round": 1, "state": "started", "seqs": [10, 11, 12, 99], "at": 1}),
        1,
        &senders,
    );
    turns.note(
        &json!({"kind": "saying", "round": 1, "id": 1, "at": 2}),
        2,
        &senders,
    );
    turns.note(
        &json!({"kind": "round", "round": 2, "state": "started", "at": 5}),
        5,
        &senders,
    );
    turns.note(
        &json!({"kind": "saying", "round": 2, "id": 2, "at": 6}),
        6,
        &senders,
    );
    let list = turns.list();
    assert_eq!(list[0].to, ["live:u1001", "live:u1002"]);
    assert!(list[1].to.is_empty());
}

/// `dropped` 认得、什么都不改；序号到人的对照只记最近的几条。
#[test]
fn dropped_is_known_and_senders_are_bounded() {
    let mut senders = Senders::default();
    let total = u64::try_from(SENDERS_MAX).unwrap() + 4;
    for seq in 0..total {
        senders.remember(seq, &format!("live:u{seq}"));
    }
    assert_eq!(senders.get(0), None);
    assert_eq!(senders.get(4), Some("live:u4"));
    assert_eq!(
        senders.get(total - 1),
        Some(format!("live:u{}", total - 1).as_str())
    );
    let mut turns = Turns::default();
    turns.note(
        &json!({"kind": "dropped", "seq": 10, "why": "full"}),
        1,
        &senders,
    );
    assert_eq!(turns.list(), Vec::<Turn>::new());
}
