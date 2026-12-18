//! 回放录音过筛子：读 LV-7 录音工具录下的 `messages.jsonl`，经平台的库解析成事件，照录下来的时刻喂给筛子（到点交
//! `Tick`），打印每一分钟和整段的统计。不联网。
//!
//! 用法：`sift <录音目录> <真实房间号> <主播的用户编号> [--plain 每分钟条数] [--show N]`
//!
//! `--show N` 打印前 N 条出去的和前 N 条被丢的，里面有录音里的原文，只在本机看。

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};

use live_bili::{Event, Parsed, RoomContext, parse_message};
use live_sieve::{Category, Config, Digest, Dropped, Input, Output, Reason, Sieve, Via};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const REASONS: [Reason; 6] = [
    Reason::Banned,
    Reason::Emoticon,
    Reason::Empty,
    Reason::Echo,
    Reason::PoolFull,
    Reason::PoolExpired,
];

/// 一分钟的统计。
#[derive(Default, Clone, Copy)]
struct Minute {
    chats: u64,
    paid: u64,
    named: u64,
    plain: u64,
    digests: u64,
    dropped: [u64; 6],
}

impl Minute {
    fn lines(&self) -> u64 {
        self.paid + self.named + self.plain
    }

    fn add(&mut self, other: &Minute) {
        self.chats += other.chats;
        self.paid += other.paid;
        self.named += other.named;
        self.plain += other.plain;
        self.digests += other.digests;
        for (a, b) in self.dropped.iter_mut().zip(other.dropped) {
            *a += b;
        }
    }
}

struct Replay {
    sieve: Sieve,
    start: Option<u64>,
    minutes: BTreeMap<u64, Minute>,
    show: usize,
    shown_out: Vec<String>,
    shown_drop: Vec<String>,
    questions_in: u64,
    questions_out: u64,
    /// 主播、房管的行（不占预算）。
    free: u64,
    questions_dropped: [u64; 6],
}

fn has_question(text: &str) -> bool {
    text.contains('?') || text.contains('？')
}

fn reason_index(reason: Reason) -> usize {
    REASONS.iter().position(|r| *r == reason).unwrap_or(0)
}

impl Replay {
    fn minute(&mut self, at: u64) -> &mut Minute {
        let start = *self.start.get_or_insert(at);
        self.minutes
            .entry(at.saturating_sub(start) / 60_000)
            .or_default()
    }

    fn handle(&mut self, at: u64, input: Input) {
        for out in self.sieve.handle(at, input) {
            let m = self.minute(at);
            match &out {
                Output::Line(line) => match line.category {
                    Category::Paid { .. } => m.paid += 1,
                    Category::Named => m.named += 1,
                    Category::Plain => m.plain += 1,
                },
                Output::Digest(_) => m.digests += 1,
                Output::Live(_) => {}
            }
            if let Output::Line(line) = &out
                && !matches!(line.category, Category::Paid { .. })
            {
                self.free += u64::from(line.via == Via::Free);
                self.questions_out += u64::from(has_question(&line.text));
            }
            if self.shown_out.len() < self.show {
                self.shown_out.push(format!("{at} {}", describe(&out)));
            }
        }
        for Dropped { reason, at, text } in self.sieve.take_dropped() {
            let index = reason_index(reason);
            self.minute(at).dropped[index] += 1;
            if has_question(&text) {
                self.questions_dropped[index] += 1;
            }
            if self.shown_drop.len() < self.show {
                self.shown_drop.push(format!("{at} {reason:?} {text}"));
            }
        }
    }

    fn feed(&mut self, at: u64, event: Event) {
        while let Some(due) = self.sieve.deadline().filter(|due| *due <= at) {
            self.handle(due, Input::Tick);
        }
        if let Event::Chat(chat) = &event {
            self.minute(at).chats += 1;
            if !chat.emoticon && has_question(&chat.text) {
                self.questions_in += 1;
            }
        }
        self.handle(at, Input::Event(event));
    }

    fn finish(&mut self) {
        while let Some(due) = self.sieve.deadline() {
            self.handle(due, Input::Tick);
        }
    }
}

fn describe(out: &Output) -> String {
    match out {
        Output::Line(l) => format!("{:?} {:?} {}：{}", l.category, l.via, l.who.name, l.text),
        Output::Digest(Digest::Echo {
            text,
            people,
            messages,
        }) => {
            format!("刷屏 {people} 人 {messages} 条：{text}")
        }
        Output::Digest(Digest::SmallGifts {
            names,
            people,
            count,
            total,
        }) => {
            format!(
                "小礼物 {people} 人 {count} 个 {} 元：{names:?}",
                total.as_f64()
            )
        }
        Output::Live(l) => format!("{l:?}"),
    }
}

fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().collect();
    let usage =
        "用法：sift <录音目录> <真实房间号> <主播的用户编号> [--plain 每分钟条数] [--show N]";
    let [_, dir, room, streamer, rest @ ..] = args.as_slice() else {
        return Err(usage.into());
    };
    let mut config = Config::default();
    let mut show = 0;
    let mut options = rest.iter();
    while let Some(option) = options.next() {
        let value = options.next().ok_or(usage)?;
        match option.as_str() {
            "--plain" => config.plain.per_minute = value.parse()?,
            "--show" => show = value.parse()?,
            _ => return Err(usage.into()),
        }
    }
    let ctx = RoomContext {
        room_id: room.parse()?,
        streamer: streamer.parse()?,
    };
    let plain = config.plain;
    let mut sieve = Sieve::new(config);
    sieve.trace(true);
    let mut replay = Replay {
        sieve,
        start: None,
        minutes: BTreeMap::new(),
        show,
        shown_out: Vec::new(),
        shown_drop: Vec::new(),
        questions_in: 0,
        questions_out: 0,
        free: 0,
        questions_dropped: [0; 6],
    };
    let file = std::fs::File::open(std::path::Path::new(dir).join("messages.jsonl"))?;
    let mut last = 0;
    for line in BufReader::new(file).lines() {
        let v: serde_json::Value = serde_json::from_str(&line?)?;
        if v["op"] != 5 {
            continue;
        }
        let at = v["t"].as_u64().ok_or("录音里的时刻不对")?;
        let (_, parsed) = parse_message(&serde_json::to_vec(&v["body"])?, &ctx);
        if let Parsed::Events(events) = parsed {
            for event in events {
                replay.feed(at, event);
                last = at;
            }
        }
    }
    let end_minute = replay
        .start
        .map_or(0, |start| last.saturating_sub(start) / 60_000);
    replay.finish();
    // 收尾时（最后一条以后）出来的算进最后一分钟。
    let tail: Vec<Minute> = replay
        .minutes
        .range(end_minute + 1..)
        .map(|(_, m)| *m)
        .collect();
    replay.minutes.retain(|k, _| *k <= end_minute);
    for m in tail {
        replay.minutes.entry(end_minute).or_default().add(&m);
    }
    report(&replay, plain);
    Ok(())
}

#[allow(clippy::cast_precision_loss)]
fn report(replay: &Replay, plain: live_sieve::Budget) {
    println!(
        "普通弹幕的预算：每分钟 {}，攒 {}\n",
        plain.per_minute, plain.burst
    );
    println!(
        "| 分钟 | 弹幕进 | 出 付费 | 出 叫名字 | 出 普通 | 摘要 | 丢 禁词 | 丢 表情 | 丢 空的 | 丢 刷屏 | 丢 池满 | 丢 过期 |"
    );
    println!("|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
    let mut total = Minute::default();
    for (k, m) in &replay.minutes {
        let d = m.dropped;
        println!(
            "| {k} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            m.chats, m.paid, m.named, m.plain, m.digests, d[0], d[1], d[2], d[3], d[4], d[5]
        );
        total.add(m);
    }
    let d = total.dropped;
    println!(
        "| 合计 | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
        total.chats,
        total.paid,
        total.named,
        total.plain,
        total.digests,
        d[0],
        d[1],
        d[2],
        d[3],
        d[4],
        d[5]
    );
    let per_minute: Vec<u64> = replay.minutes.values().map(Minute::lines).collect();
    let plain_per_minute: Vec<u64> = replay.minutes.values().map(|m| m.plain).collect();
    let pct = |n: u64| {
        if total.chats == 0 {
            0.0
        } else {
            n as f64 * 100.0 / total.chats as f64
        }
    };
    println!();
    println!(
        "出去的行 {}（占进来的弹幕 {:.1}%），摘要 {}；每分钟出去的行 最多 {} 最少 {}；普通的行 最多 {} 最少 {}",
        total.lines(),
        pct(total.lines()),
        total.digests,
        per_minute.iter().max().unwrap_or(&0),
        per_minute.iter().min().unwrap_or(&0),
        plain_per_minute.iter().max().unwrap_or(&0),
        plain_per_minute.iter().min().unwrap_or(&0),
    );
    let s = replay.sieve.stats();
    println!(
        "只记数的：进场 {}、关注 {}、分享 {}、数值 {}、连接 {}；礼物 {} 条，并完进小礼物摘要的 {} 份；刷屏表丢最旧的 {} 次",
        s.enters,
        s.follows,
        s.shares,
        s.counts,
        s.connections,
        s.gifts,
        s.small_gifts,
        s.echo_evicted
    );
    println!(
        "摘要：刷屏 {}、小礼物 {}；主播、房管的行（不占预算）{}；开播下播 {}",
        s.out_echo, s.out_small_gifts, replay.free, s.out_live
    );
    println!(
        "丢掉的弹幕：刷屏 {}，预算（池满 {} + 过期 {}）{}，禁词 {}、表情 {}、空的 {}",
        d[3],
        d[4],
        d[5],
        d[4] + d[5],
        d[0],
        d[1],
        d[2]
    );
    let q = replay.questions_dropped;
    println!(
        "带问号的弹幕（不算表情）{} 条，出去 {} 条；丢掉的：刷屏 {}，池满 {}，过期 {}，禁词 {}，空的 {}",
        replay.questions_in, replay.questions_out, q[3], q[4], q[5], q[0], q[2]
    );
    if replay.show > 0 {
        println!("\n前 {} 条出去的：", replay.show);
        for line in &replay.shown_out {
            println!("  {line}");
        }
        println!("前 {} 条丢掉的：", replay.show);
        for line in &replay.shown_drop {
            println!("  {line}");
        }
    }
}
