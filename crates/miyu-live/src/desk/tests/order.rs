//! 几条同时问判官（施工 LV-35 验收第 2 条）：后问的先判完时照记进会话的先后告诉引擎；同时在路上的 `model.call` 不超过
//! 四个；直播关掉时不等扣着的判官，之后放开的回答不引起 `conversation.write`，问判官的线程收干净；推来的新规矩对之后的
//! 弹幕生效，已经在问的照旧。

use std::time::Duration;

use super::court::{court, plain, wait_for};
use crate::bench::BENCH_MAX;
use crate::desk::Signal;
use crate::judge::Referee;
use crate::reply::{Judge, Rules};

/// 第一条的 `model.call` 扣着、第二条的先回：第二条判完了也不告诉引擎；放开第一条以后照 1、2 告诉。
#[test]
fn writes_follow_the_recorded_order() {
    let court = court(
        "desk-order-late",
        Rules::default(),
        Referee::load().unwrap(),
    );
    court.script.held.lock().unwrap().insert(10);
    court.push(plain(1001, "第一条"));
    court.hold.wait_inside(1, Duration::from_secs(5));
    court.push(plain(1002, "第二条"));
    wait_for("the second verdict", || court.judged() == 1);
    assert_eq!(court.sent("model.call").len(), 2);
    std::thread::sleep(Duration::from_millis(100));
    assert!(court.writes().is_empty(), "the second one waits");
    court.hold.release("10");
    wait_for("both writes", || court.written().len() == 2);
    assert_eq!(court.written(), [10, 11]);
}

/// 六条一起来、判官的回答都扣着：在路上的 `model.call` 只有四个，另外两条排着、还没问；放开以后六条都判完，照先后告诉
/// 引擎，最多同时也只有四个。
#[test]
fn at_most_four_judges_are_in_flight() {
    let court = court(
        "desk-order-four",
        Rules::default(),
        Referee::load().unwrap(),
    );
    court
        .script
        .hold_all
        .store(true, std::sync::atomic::Ordering::SeqCst);
    for n in 0..6 {
        court.push(plain(1001 + n, &format!("第{n}条")));
    }
    wait_for("six recorded", || court.recorded() == 6);
    court.hold.wait_inside(BENCH_MAX, Duration::from_secs(5));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(court.hold.inside(), 4);
    assert_eq!(court.sent("model.call").len(), 4, "two are still queued");
    court.hold.release_all();
    wait_for("six writes", || court.written().len() == 6);
    assert_eq!(court.written(), [10, 11, 12, 13, 14, 15]);
    assert_eq!(court.hold.most(), 4);
    assert_eq!(court.hold.entered(), 6);
    assert!(court.probe.workers() <= BENCH_MAX);
}

/// 直播关掉时判官的回答扣着：记行的那一头马上退出（不等判官）；之后放开的回答不引起 `conversation.write`；问判官的
/// 线程问完以后都退出；排着还没问的不再问。
#[test]
fn closing_does_not_wait_for_the_judge() {
    let court = court("desk-order-off", Rules::default(), Referee::load().unwrap());
    court
        .script
        .hold_all
        .store(true, std::sync::atomic::Ordering::SeqCst);
    for n in 0..6 {
        court.push(plain(1001 + n, &format!("第{n}条")));
    }
    court.hold.wait_inside(BENCH_MAX, Duration::from_secs(5));
    let took = court.close();
    assert!(took < Duration::from_secs(1), "closing took {took:?}");
    court.hold.release_all();
    wait_for("the judges to finish", || court.hold.inside() == 0);
    wait_for("the threads to exit", || court.probe.workers() == 0);
    std::thread::sleep(Duration::from_millis(100));
    assert!(court.writes().is_empty(), "{:?}", court.writes());
    assert_eq!(
        court.sent("model.call").len(),
        4,
        "the queued two were dropped"
    );
}

/// 推来新的规矩：已经在问判官的那一条照旧（判完要接才告诉引擎），之后的照新的（都接，不问）。
#[test]
fn new_rules_apply_to_later_lines() {
    let court = court(
        "desk-order-rules",
        Rules::default(),
        Referee::load().unwrap(),
    );
    court.script.held.lock().unwrap().insert(10);
    court.push(plain(1001, "第一条"));
    court.hold.wait_inside(1, Duration::from_secs(5));
    court.inbox.signal(Signal::Rules(Rules {
        judge: Judge::All,
        ..Rules::default()
    }));
    court.push(plain(1002, "第二条"));
    wait_for("the second recorded", || court.recorded() == 2);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(court.sent("model.call").len(), 1, "the second is not asked");
    assert!(court.writes().is_empty(), "the second waits for the first");
    court.hold.release("10");
    wait_for("both writes", || court.written() == [10, 11]);
}
