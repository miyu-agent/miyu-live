//! 字幕的清空时刻（手拨的时钟、状态机直接喂）、整份重写、写的线程不挡调用的一方。

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;

use super::{AI_FILE, Board, File, HEARD_FILE, Subtitles};
use crate::clock::{ManualClock, SystemClock};
use crate::eventlog::EventLog;
use crate::testdir::TempDir;

/// AI 的一句：开始播时有字；说完以后 2 秒才清空，不早不晚；被停的也一样。
#[test]
fn the_ai_line_is_cleared_two_seconds_after_it_was_said() {
    let mut subs = Subtitles::default();
    let out = subs.handle(
        1_000,
        &json!({"kind": "saying", "round": 1, "id": 7, "text": "大家好。", "duration_ms": 900}),
    );
    assert_eq!(out, [(File::Ai, "大家好。".to_string())]);
    assert_eq!(subs.deadline(), None);
    subs.handle(
        1_900,
        &json!({"kind": "said", "round": 1, "id": 7, "outcome": "finished"}),
    );
    assert_eq!(subs.deadline(), Some(3_900));
    assert!(subs.tick(3_899).is_empty());
    assert_eq!(subs.tick(3_900), [(File::Ai, String::new())]);
    assert_eq!(subs.deadline(), None);
    subs.handle(5_000, &json!({"kind": "saying", "id": 8, "text": "第二句"}));
    subs.handle(
        5_100,
        &json!({"kind": "said", "id": 8, "outcome": "stopped"}),
    );
    assert_eq!(subs.deadline(), Some(7_100));
}

/// 下一句已经开始了，上一句的「说完」不清掉它。
#[test]
fn a_late_said_for_the_previous_line_does_not_clear_the_next() {
    let mut subs = Subtitles::default();
    subs.handle(0, &json!({"kind": "saying", "id": 1, "text": "一"}));
    subs.handle(500, &json!({"kind": "saying", "id": 2, "text": "二"}));
    subs.handle(
        600,
        &json!({"kind": "said", "id": 1, "outcome": "finished"}),
    );
    assert_eq!(subs.deadline(), None);
    assert!(subs.tick(10_000).is_empty());
}

/// 听到的一句前面带说话人，8 秒以后清空；新的一句重新算 8 秒。别的事件不动字幕。
#[test]
fn the_heard_line_has_the_speaker_and_is_cleared_after_eight_seconds() {
    let mut subs = Subtitles::default();
    let out = subs.handle(
        2_000,
        &json!({"kind": "heard", "speaker": "样本主播", "text": "今天唱首歌。", "to": "ai"}),
    );
    assert_eq!(out, [(File::Heard, "样本主播: 今天唱首歌。".to_string())]);
    assert_eq!(subs.deadline(), Some(10_000));
    subs.handle(
        5_000,
        &json!({"kind": "heard", "speaker": "#2", "text": "好。", "to": "other"}),
    );
    assert!(subs.tick(10_000).is_empty());
    assert_eq!(subs.tick(13_000), [(File::Heard, String::new())]);
    assert!(
        subs.handle(14_000, &json!({"kind": "round", "state": "started"}))
            .is_empty()
    );
}

/// 写的线程：起来时两个文件都是空的；事件进日志、字幕照写（整份、没有留下临时文件）；时钟到点清空。
#[test]
fn the_board_writes_files_and_the_log() {
    let dir = TempDir::new("board");
    let log = Arc::new(EventLog::new(Some(dir.path())));
    let clock = ManualClock::default();
    let board = Board::start(Some(dir.path()), Arc::clone(&log), Arc::new(clock.clone()));
    let ai = dir.path().join(AI_FILE);
    let heard = dir.path().join(HEARD_FILE);
    let read = |path: &std::path::Path| std::fs::read_to_string(path).unwrap_or_default();
    let wait = |what: &dyn Fn() -> bool| {
        let began = Instant::now();
        while !what() && began.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(what());
    };
    wait(&|| ai.exists() && heard.exists());
    assert!(board.push(vec![
        json!({"kind": "saying", "id": 1, "text": "欢迎"}),
        json!({"kind": "heard", "speaker": "样本主播", "text": "开始了"}),
    ]));
    wait(&|| read(&ai) == "欢迎" && read(&heard) == "样本主播: 开始了");
    assert!(!dir.path().join(format!("{AI_FILE}.tmp")).exists());
    clock.set(8_000);
    // 叫醒写的线程：时钟是手拨的，它照旧按算好的时刻醒，交一批空的让它马上看一次。
    assert!(board.push(Vec::new()));
    wait(&|| read(&heard).is_empty());
    assert_eq!(read(&ai), "欢迎", "the AI line was never said, so it stays");
    let log_text = || read(&dir.path().join(crate::eventlog::FILE));
    wait(&|| log_text().lines().count() == 2);
    assert!(log_text().contains("\"kind\":\"stage\""));
    assert_eq!(
        board.paths(),
        Some((ai.clone(), heard.clone())),
        "status prints these"
    );
}

/// 引擎那一头不能等：写的线程卡着时，排满了就丢、交回 `false`，`push` 不挡。
#[test]
fn push_never_blocks() {
    let board = Board::start(
        None,
        Arc::new(EventLog::new(None)),
        Arc::new(SystemClock::default()),
    );
    let began = Instant::now();
    for _ in 0..10_000 {
        board.push(vec![json!({"kind": "round"})]);
    }
    assert!(began.elapsed() < Duration::from_secs(5));
}

/// 引擎的新事件 `dropped`（施工 LV-41 戊）和带 `seqs` 的 `round`：字幕不动，正在显示的那一句也不清。
#[test]
fn dropped_and_round_seqs_leave_the_subtitles_alone() {
    let mut subtitles = Subtitles::default();
    let shown = subtitles.handle(
        0,
        &json!({"kind": "saying", "round": 1, "id": 1, "text": "样本"}),
    );
    assert_eq!(shown, [(File::Ai, "样本".to_string())]);
    for event in [
        json!({"kind": "dropped", "seq": 12, "why": "full"}),
        json!({"kind": "round", "round": 1, "state": "started", "seqs": [12]}),
    ] {
        assert!(subtitles.handle(10, &event).is_empty(), "{event}");
    }
    assert_eq!(subtitles.deadline(), None, "the line is still on screen");
}

/// `subtitle.js`（施工 LV-46）：起来时写一份空的（seq 0）；AI 的一句开始、过了留的 2 秒清空、听到一句、8 秒清空各重写一次，
/// `seq` 一次加一；说完（`said`）本身不重写；里面是没有断行的原文，哪怕宽度是 8，txt 照旧断行。
#[test]
fn the_script_follows_every_change_with_the_raw_text() {
    let dir = TempDir::new("board-script");
    let log = Arc::new(EventLog::new(Some(dir.path())));
    let clock = ManualClock::default();
    let board = Board::start(Some(dir.path()), log, Arc::new(clock.clone()));
    board.set_width(8);
    let script = || {
        let text = std::fs::read_to_string(dir.path().join(crate::subtitle_page::SCRIPT_FILE))
            .unwrap_or_default();
        let inner = text
            .strip_prefix("miyuSubtitle(")
            .and_then(|rest| rest.strip_suffix(");"))
            .map(str::to_string);
        inner.and_then(|inner| serde_json::from_str::<serde_json::Value>(&inner).ok())
    };
    let wait_seq = |seq: u64| {
        let began = Instant::now();
        while script().is_none_or(|now| now["seq"] != seq)
            && began.elapsed() < Duration::from_secs(5)
        {
            std::thread::sleep(Duration::from_millis(5));
        }
        let now = script().unwrap_or_default();
        assert_eq!(now["seq"], seq, "{now}");
        now
    };
    let first = wait_seq(0);
    assert_eq!(
        (first["ai"].as_str(), first["heard"].as_str()),
        (Some(""), Some(""))
    );
    let sentence = "今天我们一起去公园散步然后再去吃一顿好吃的晚饭吧";
    assert!(board.push(vec![json!({"kind": "saying", "id": 1, "text": sentence})]));
    let now = wait_seq(1);
    assert_eq!(now["ai"], sentence, "no line breaks in the script");
    assert!(
        std::fs::read_to_string(dir.path().join(AI_FILE))
            .unwrap_or_default()
            .contains('\n'),
        "the txt is still wrapped"
    );
    assert!(board.push(vec![
        json!({"kind": "said", "id": 1, "outcome": "finished"})
    ]));
    // 等写的线程处理完「说完」（日志里有两条事件），再拨时钟：不然它按拨过的时刻算留 2 秒。
    let began = Instant::now();
    let logged = || {
        std::fs::read_to_string(dir.path().join(crate::eventlog::FILE))
            .unwrap_or_default()
            .lines()
            .count()
    };
    while logged() < 2 && began.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(logged(), 2);
    // 日志先记、状态机后算：再留一点时间给它算完。
    std::thread::sleep(Duration::from_millis(50));
    clock.set(2_000);
    assert!(board.push(Vec::new()));
    let now = wait_seq(2);
    assert_eq!(now["ai"], "", "cleared two seconds after it was said");
    assert!(board.push(vec![
        json!({"kind": "heard", "speaker": "#2", "text": "经常死机，卡屏，蓝屏之类的"})
    ]));
    let now = wait_seq(3);
    assert_eq!(now["heard"], "#2: 经常死机，卡屏，蓝屏之类的");
    clock.set(10_000);
    assert!(board.push(Vec::new()));
    let now = wait_seq(4);
    assert_eq!(now["heard"], "", "cleared after eight seconds");
    assert!(dir.path().join(crate::subtitle_page::PAGE_FILE).exists());
}
