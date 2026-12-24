//! 字幕换段、清空的时刻（手拨的时钟、状态机直接喂）、整份重写、写的线程不挡调用的一方。怎么切在 `chunks/tests.rs`。

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{AI_FILE, Board, File, HEARD_FILE, Subtitles};
use crate::clock::{ManualClock, SystemClock};
use crate::eventlog::EventLog;
use crate::testdir::TempDir;

fn saying(id: u64, text: &str, duration: u64) -> Value {
    json!({"kind": "saying", "round": 1, "id": id, "text": text, "duration_ms": duration})
}

fn said(id: u64, outcome: &str) -> Value {
    json!({"kind": "said", "round": 1, "id": id, "outcome": outcome})
}

fn ai(text: &str) -> (File, String) {
    (File::Ai, text.to_string())
}

/// 从 `from` 起照 [`Subtitles::deadline`] 一次一次到点，直到没有了或者过了 `until`：每次什么时刻、写了什么。
fn play(subs: &mut Subtitles, until: u64) -> Vec<(u64, String)> {
    let mut out = Vec::new();
    while let Some(at) = subs.deadline().filter(|at| *at <= until) {
        assert!(
            at == 0 || subs.tick(at - 1).is_empty(),
            "nothing before {at}"
        );
        for (file, text) in subs.tick(at) {
            assert_eq!(file, File::Ai);
            out.push((at, text));
        }
        assert!(subs.deadline().is_none_or(|next| next > at));
    }
    out
}

/// 一句 10 秒、切成 5 段：第一段马上出，后面的照分量到点换；最后一段等到说完，再留 600 毫秒清空，不早不晚。
#[test]
fn a_long_line_comes_out_piece_by_piece() {
    let mut subs = Subtitles::default();
    // 每段 8 个字，前四段后面是逗号（10 份），最后一段后面是句号（9.3 份）：一共 49.3 份。
    let text = "一二三四五六七八，二二三四五六七八，三二三四五六七八，四二三四五六七八，五二三四五六七八。";
    assert_eq!(
        subs.handle(1_000, &saying(7, text, 10_000)),
        [ai("一二三四五六七八")]
    );
    let step = |n: u64| 1_000 + 10_000 * 1_000 * n / 4_930;
    assert_eq!(
        play(&mut subs, 60_000),
        [
            (step(1), "二二三四五六七八".to_string()),
            (step(2), "三二三四五六七八".to_string()),
            (step(3), "四二三四五六七八".to_string()),
            (step(4), "五二三四五六七八".to_string()),
        ]
    );
    // 说完来得比算的晚：最后一段一直在，到说完再留 600 毫秒。
    assert!(subs.tick(12_000).is_empty());
    assert!(subs.handle(12_500, &said(7, "finished")).is_empty());
    assert_eq!(play(&mut subs, 60_000), [(13_100, String::new())]);
    assert_eq!(subs.deadline(), None);
}

/// 说完来得比算的早：最后一段马上出来，中间没轮到的不补，再留 600 毫秒。到点晚了的直接到该出的那一段。
#[test]
fn an_early_said_jumps_to_the_last_piece() {
    let text = "一二三四五六七八，二二三四五六七八，三二三四五六七八，四二三四五六七八。";
    let mut subs = Subtitles::default();
    subs.handle(0, &saying(1, text, 8_000));
    assert_eq!(
        subs.handle(1_000, &said(1, "finished")),
        [ai("四二三四五六七八")]
    );
    assert_eq!(play(&mut subs, 60_000), [(1_600, String::new())]);
    subs.handle(10_000, &saying(2, text, 8_000));
    assert_eq!(subs.tick(15_000), [ai("三二三四五六七八")], "a late tick");
}

/// 太短的一段至少显示 500 毫秒，后面的往后推。
#[test]
fn a_short_piece_borrows_from_the_next() {
    let mut subs = Subtitles::default();
    subs.handle(
        0,
        &saying(1, "一二三四，二二三四，三二三四五六七八九十。", 1_600),
    );
    let got: Vec<u64> = play(&mut subs, 60_000)
        .into_iter()
        .map(|(at, _)| at)
        .collect();
    assert_eq!(got, [500, 1_000]);
}

/// 被人声打断留着的（`held`）、停下的（`stopped`）：马上清空，后面的不再出；同一句再来，从第一段重新出。
#[test]
fn a_stopped_line_goes_at_once_and_starts_over() {
    let text = "一二三四五六七八，二二三四五六七八。";
    for outcome in ["held", "stopped"] {
        let mut subs = Subtitles::default();
        subs.handle(0, &saying(3, text, 4_000));
        assert_eq!(play(&mut subs, 3_000).len(), 1);
        assert_eq!(subs.handle(3_000, &said(3, outcome)), [ai("")], "{outcome}");
        assert_eq!(subs.deadline(), None);
        assert_eq!(
            subs.handle(9_000, &saying(3, text, 4_000)),
            [ai("一二三四五六七八")]
        );
        assert_eq!(play(&mut subs, 60_000).len(), 1);
    }
}

/// 同一轮里下一句紧接着来：直接换，中间没有写过空的。
#[test]
fn the_next_line_replaces_without_a_blank() {
    let mut subs = Subtitles::default();
    let mut writes = subs.handle(0, &saying(1, "第一句话说完了。", 1_500));
    writes.extend(subs.handle(1_500, &said(1, "finished")));
    writes.extend(subs.tick(1_900));
    writes.extend(subs.handle(2_099, &saying(2, "第二句话接着来。", 1_500)));
    writes.extend(subs.tick(2_200));
    assert_eq!(writes, [ai("第一句话说完了"), ai("第二句话接着来")]);
    assert_eq!(subs.deadline(), None, "the old one no longer clears it");
}

/// 场景关了：马上清空，没出的不再出。
#[test]
fn closing_the_scene_clears_at_once() {
    let mut subs = Subtitles::default();
    subs.handle(0, &saying(1, "一二三四五六七八，二二三四五六七八。", 4_000));
    assert_eq!(subs.clear(), [ai(""), (File::Heard, String::new())]);
    assert_eq!(subs.deadline(), None);
}

/// 随便什么字、什么时长、什么时候说完：每段不超过上限，先后和原文一致，两段之间至少 500 毫秒，最后一段一定出来过。
#[test]
fn random_lines_keep_their_order_and_reach_the_end() {
    const BITS: &[&str] = &[
        "我",
        "今天去公园",
        "，",
        "。",
        "、",
        "；",
        "：",
        "？",
        "！",
        "……",
        "「",
        "」",
        "“",
        "”",
        "（",
        "）",
        " ",
        "  ",
        "\n",
        "Rust",
        "a",
        "GPU",
        "18.2",
        "2026年",
        "3 GB",
        "zorin.com",
        "https://a.b/c-d_e",
        ".",
        ",",
        "!",
        "...",
        "don't",
        "50%",
        "第3集",
        "😀",
        "あいう",
        "ー",
        "é",
        "averyveryverylongwordthatdoesnotfitanywhere",
        "哈哈哈哈哈哈哈哈哈哈哈哈哈哈哈哈哈哈哈哈",
    ];
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut random = move |below: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % below
    };
    for round in 0..3_000 {
        let text: String = (0..random(14))
            .map(|_| BITS[usize::try_from(random(BITS.len() as u64)).unwrap()])
            .collect();
        let width = random(21);
        let widest = if width == 0 { 16 } else { width.min(16) };
        let mut subs = Subtitles::default();
        subs.set_width(width);
        let duration = random(20_000);
        let mut parts: Vec<(u64, String)> = subs
            .handle(0, &saying(round, &text, duration))
            .into_iter()
            .map(|(_, part)| (0, part))
            .collect();
        let end = random(20_000);
        parts.extend(play(&mut subs, end));
        assert!(
            parts.windows(2).all(|two| two[1].0 >= two[0].0 + 500),
            "{text:?}"
        );
        for (_, part) in subs.handle(end, &said(round, "finished")) {
            parts.push((end, part));
        }
        let limit = usize::try_from(widest * 2).unwrap();
        let mut rest = text.as_str();
        for (_, part) in &parts {
            let cols: usize = part.chars().map(crate::wrap::columns).sum();
            assert!(cols <= limit, "{part:?} in {text:?} at {width}");
            let at = rest.find(part.as_str());
            rest = &rest[at.unwrap_or_else(|| panic!("{part:?} in {text:?}")) + part.len()..];
        }
        let last = super::chunks::split(&text, width)
            .last()
            .cloned()
            .unwrap_or_default();
        assert_eq!(
            parts.last().unwrap().1,
            super::chunks::shown(&last),
            "{text:?}"
        );
    }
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

/// `subtitle.js`（施工 LV-46、LV-78）：起来时写一份空的（seq 0）；AI 的一段一段出、过了留的 600 毫秒清空、听到一句、8 秒清空各
/// 重写一次，`seq` 一次加一；说完（`said`）本身不重写；两个文件都是一段一段的，「听到的」在 js 里没有断行、在 txt 里照旧断。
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
    let read = |file: &str| std::fs::read_to_string(dir.path().join(file)).unwrap_or_default();
    assert!(board.push(vec![saying(1, "今天去公园散步，然后吃晚饭吧。", 3_000)]));
    let now = wait_seq(1);
    assert_eq!(now["ai"], "今天去公园散步");
    assert_eq!(read(AI_FILE), "今天去公园散步");
    clock.set(1_900);
    assert!(board.push(Vec::new()));
    let now = wait_seq(2);
    assert_eq!(now["ai"], "然后吃晚饭吧");
    assert_eq!(read(AI_FILE), "然后吃晚饭吧");
    assert!(board.push(vec![
        json!({"kind": "said", "id": 1, "outcome": "finished"})
    ]));
    // 等写的线程处理完「说完」（日志里有两条事件），再拨时钟：不然它按拨过的时刻算留多久。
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
    clock.set(2_500);
    assert!(board.push(Vec::new()));
    let now = wait_seq(3);
    assert_eq!(now["ai"], "", "cleared 600 ms after it was said");
    assert!(board.push(vec![
        json!({"kind": "heard", "speaker": "#2", "text": "经常死机，卡屏，蓝屏之类的"})
    ]));
    let now = wait_seq(4);
    assert_eq!(
        now["heard"], "#2: 经常死机，卡屏，蓝屏之类的",
        "no line breaks in the script"
    );
    assert!(read(HEARD_FILE).contains('\n'), "the txt is still wrapped");
    clock.set(10_500);
    assert!(board.push(Vec::new()));
    let now = wait_seq(5);
    assert_eq!(now["heard"], "", "cleared after eight seconds");
    assert!(dir.path().join(crate::subtitle_page::PAGE_FILE).exists());
}
