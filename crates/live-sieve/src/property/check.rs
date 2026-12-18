//! 性质的检查：读一次运行的记录，交回发现的问题（空的是没问题）。

use live_event::Event;

use super::Record;
use crate::{Budget, Category, Config, Digest, Line, Output, Paid, Via};

fn lines(record: &Record) -> impl Iterator<Item = (u64, &Line)> {
    record.outputs.iter().filter_map(|(at, out)| match out {
        Output::Line(line) => Some((*at, line)),
        _ => None,
    })
}

/// 付费的：醒目留言、上舰一条对一条，金额相等；礼物金额合计等于出去的礼物行加小礼物摘要；单条到了门槛的礼物合计不超过
/// 出去的礼物行（它们一定单独出了，不会进摘要）；出去的礼物行都到了门槛。
pub(super) fn check_money(record: &Record, config: &Config) -> Vec<String> {
    let mut problems = Vec::new();
    let (mut sc_in, mut sc_n_in, mut m_in, mut m_n_in) = (0u64, 0u64, 0u64, 0u64);
    let (mut gift_in, mut big_in) = (0u64, 0u64);
    for (_, event) in &record.events {
        match event {
            Event::SuperChat(sc) => {
                sc_in += sc.price.milli;
                sc_n_in += 1;
            }
            Event::Membership(m) => {
                m_in += m.price.milli;
                m_n_in += 1;
            }
            Event::Gift(g) if g.paid => {
                gift_in += g.total.milli;
                if g.total >= config.thank_from {
                    big_in += g.total.milli;
                }
            }
            _ => {}
        }
    }
    let (mut sc_out, mut sc_n_out, mut m_out, mut m_n_out, mut gift_out) = (0, 0, 0, 0, 0u64);
    for (_, line) in lines(record) {
        match &line.category {
            Category::Paid { amount, what } => match what {
                Paid::SuperChat => {
                    sc_out += amount.milli;
                    sc_n_out += 1;
                }
                Paid::Membership { .. } => {
                    m_out += amount.milli;
                    m_n_out += 1;
                }
                Paid::Gift { .. } => {
                    gift_out += amount.milli;
                    if *amount < config.thank_from {
                        problems.push(format!("不到门槛的礼物单独出了：{line:?}"));
                    }
                }
            },
            Category::Named | Category::Plain => {}
        }
    }
    let small: u64 = record
        .outputs
        .iter()
        .map(|(_, out)| match out {
            Output::Digest(Digest::SmallGifts { total, .. }) => total.milli,
            _ => 0,
        })
        .sum();
    if (sc_in, sc_n_in) != (sc_out, sc_n_out) {
        problems.push(format!(
            "醒目留言 进 {sc_n_in} 条 {sc_in}，出 {sc_n_out} 条 {sc_out}"
        ));
    }
    if (m_in, m_n_in) != (m_out, m_n_out) {
        problems.push(format!(
            "上舰 进 {m_n_in} 条 {m_in}，出 {m_n_out} 条 {m_out}"
        ));
    }
    if gift_in != gift_out + small {
        problems.push(format!("礼物 进 {gift_in}，出 {gift_out} + 摘要 {small}"));
    }
    if big_in > gift_out {
        problems.push(format!(
            "到了门槛的礼物 {big_in}，单独出去的只有 {gift_out}"
        ));
    }
    problems
}

/// 任意一段 60 秒（两头都算）里，占这一份预算出去的不超过每分钟的条数加攒的上限。普通的行只占普通的预算；不占预算的
/// 只有主播、房管和付费的。
pub(super) fn check_budget(record: &Record, config: &Config) -> Vec<String> {
    let mut problems = Vec::new();
    let mut plain = Vec::new();
    let mut named = Vec::new();
    for (at, line) in lines(record) {
        match line.via {
            Via::Plain => plain.push(at),
            Via::Named => named.push(at),
            Via::Free => {
                let exempt = line.who.streamer
                    || line.who.moderator
                    || matches!(line.category, Category::Paid { .. });
                if !exempt {
                    problems.push(format!("没占预算的普通行：{line:?}"));
                }
            }
        }
        if line.category == Category::Plain && line.via == Via::Named {
            problems.push(format!("普通的行占了叫名字的预算：{line:?}"));
        }
        if matches!(line.category, Category::Paid { .. }) && line.via != Via::Free {
            problems.push(format!("付费的行占了预算：{line:?}"));
        }
    }
    problems.extend(window("普通", &plain, config.plain));
    problems.extend(window("叫了名字的", &named, config.named));
    problems
}

/// 滑动的一分钟：从每一条起往后 60 秒（含）里有几条。
fn window(what: &str, times: &[u64], budget: Budget) -> Option<String> {
    let limit = usize::try_from(budget.per_minute + budget.burst).unwrap_or(usize::MAX);
    let mut end = 0;
    for (start, at) in times.iter().enumerate() {
        while end < times.len() && times[end] <= at + 60_000 {
            end += 1;
        }
        if end - start > limit {
            return Some(format!(
                "{what}：从 {at} 起的一分钟里出去了 {} 条，上限 {limit}",
                end - start
            ));
        }
    }
    None
}

/// 主播的弹幕一条不丢、照先后、文字不变、马上出。
pub(super) fn check_streamer(record: &Record) -> Vec<String> {
    let came: Vec<(u64, &str)> = record
        .events
        .iter()
        .filter_map(|(at, e)| match e {
            Event::Chat(c) if c.is_streamer => Some((*at, c.text.as_str())),
            _ => None,
        })
        .collect();
    let went: Vec<(u64, &str)> = lines(record)
        .filter(|(_, l)| l.who.streamer)
        .map(|(at, l)| (at, l.text.as_str()))
        .collect();
    if came == went {
        Vec::new()
    } else {
        vec![format!(
            "主播的弹幕 进 {} 条，出 {} 条",
            came.len(),
            went.len()
        )]
    }
}
