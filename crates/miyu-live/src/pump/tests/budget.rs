//! 开着时改每分钟处理的弹幕（施工 LV-41 乙）：共用的数改了以后，弹幕的那一头下一圈换上筛子的预算，之后一分钟里放过的
//! 条数照新的数；`Watch::budget` 跟着换；后台日志记一条 `budget`。钟是手拨的（直接交毫秒数）。

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

use super::{Rig, chat, rig};
use crate::desk::Inbox;
use crate::pump::Pump;

/// 从 `from` 起每秒一条不一样的普通弹幕，一共 60 条，到点的事都补上；交回放进排队的条数。
fn one_minute(pump: &mut Pump, inbox: &Inbox, from: u64) -> usize {
    for n in 0..60u64 {
        let at = from + n * 1_000;
        pump.due(at);
        pump.event(
            at,
            chat(
                3000 + n,
                "样本观众",
                &format!("第{from}-{n}句不一样的话"),
                false,
            ),
        );
    }
    pump.due(from + 60_000);
    inbox.take_all().len()
}

/// 每分钟 20 条（攒 5 条）：头一分钟放 25 条上下；改成 60 条以后，下一分钟每秒一条都放；`Watch::budget` 从 20 换成 60，
/// 后台日志记一条。没改的时候问几次都不换。
#[test]
fn a_new_budget_applies_within_the_next_minute() {
    let Rig {
        pump,
        inbox,
        watch,
        log,
        _dir,
        ..
    } = rig("pump-budget", &[]);
    let wanted = Arc::new(AtomicU64::new(20));
    let mut pump = pump.budget(Arc::clone(&wanted));
    assert_eq!(watch.lock().unwrap().budget, 20);
    pump.rebudget(0);
    let before = one_minute(&mut pump, &inbox, 0);
    assert!((20..=27).contains(&before), "{before}");
    wanted.store(60, Ordering::SeqCst);
    pump.rebudget(60_000);
    assert_eq!(watch.lock().unwrap().budget, 60);
    let after = one_minute(&mut pump, &inbox, 60_500);
    assert!(after >= 58, "{after}");
    let budgets: Vec<Value> = std::fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["kind"] == "budget")
        .collect();
    assert_eq!(budgets.len(), 1, "{budgets:?}");
    assert_eq!(budgets[0]["per_minute"], 60);
}
