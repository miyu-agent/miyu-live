//! 回放录音：把 `record` 录下的 `messages.jsonl` 逐条交给解析，按命令统计解析成了哪种事件。不联网。
//!
//! 用法：`replay <录音目录> <真实房间号> <主播的用户编号>`

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};

use live_bili::{Event, Parsed, RoomContext, parse_message};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

fn kind(e: &Event) -> String {
    match e {
        Event::Chat(c) if c.emoticon => "弹幕（表情）".into(),
        Event::Chat(_) => "弹幕".into(),
        Event::Gift(g) if g.paid => "礼物（付费）".into(),
        Event::Gift(_) => "礼物（免费）".into(),
        Event::SuperChat(_) => "醒目留言".into(),
        Event::Membership(_) => "上舰".into(),
        Event::Enter(_) => "进场".into(),
        Event::Follow(_) => "关注".into(),
        Event::Share(_) => "分享".into(),
        Event::LiveStart => "开播".into(),
        Event::LiveEnd => "下播".into(),
        Event::Count { kind, .. } => format!("数值（{kind:?}）"),
        Event::Connection(_) => "连接状态".into(),
    }
}

fn incomplete(e: &Event) -> Option<bool> {
    match e {
        Event::Chat(c) => Some(c.user.name_incomplete),
        Event::Gift(g) => Some(g.user.name_incomplete),
        Event::Enter(u) | Event::Follow(u) | Event::Share(u) => Some(u.name_incomplete),
        _ => None,
    }
}

fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().collect();
    let [_, dir, room, streamer] = args.as_slice() else {
        return Err("用法：replay <录音目录> <真实房间号> <主播的用户编号>".into());
    };
    let ctx = RoomContext {
        room_id: room.parse()?,
        streamer: streamer.parse()?,
    };
    let file = std::fs::File::open(std::path::Path::new(dir).join("messages.jsonl"))?;
    // 命令 → （条数，结果 → 条数）
    let mut table: BTreeMap<String, (u64, BTreeMap<String, u64>)> = BTreeMap::new();
    let (mut names_total, mut names_incomplete) = (0u64, 0u64);
    let mut gift_yuan = 0u64;
    for line in BufReader::new(file).lines() {
        let line = line?;
        let v: serde_json::Value = serde_json::from_str(&line)?;
        if v["op"] != 5 {
            continue;
        }
        let body = serde_json::to_vec(&v["body"])?;
        let (cmd, parsed) = parse_message(&body, &ctx);
        let row = table
            .entry(cmd.unwrap_or_else(|| "（没有命令名）".into()))
            .or_default();
        row.0 += 1;
        let outcomes: Vec<String> = match parsed {
            Parsed::Events(evs) => evs
                .iter()
                .map(|e| {
                    if let Some(i) = incomplete(e) {
                        names_total += 1;
                        names_incomplete += u64::from(i);
                    }
                    if let Event::Gift(g) = e {
                        gift_yuan += g.total.milli;
                    }
                    kind(e)
                })
                .collect(),
            Parsed::Ignored => vec!["认识、不交事件".into()],
            Parsed::Unknown => vec!["不认识".into()],
            Parsed::Failed => vec!["解析失败".into()],
        };
        for o in outcomes {
            *row.1.entry(o).or_default() += 1;
        }
    }
    println!("| 命令 | 条数 | 解析结果 |\n|---|---:|---|");
    for (cmd, (n, outcomes)) in &table {
        let o: Vec<String> = outcomes.iter().map(|(k, v)| format!("{k} {v}")).collect();
        println!("| `{cmd}` | {n} | {} |", o.join("，"));
    }
    println!("\n带用户的事件 {names_total} 个，名字不完整的 {names_incomplete} 个");
    println!(
        "礼物总价合计 {} 元",
        f64::from(u32::try_from(gift_yuan).unwrap_or(u32::MAX)) / 1000.0
    );
    Ok(())
}
