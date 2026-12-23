//! 施工 LV-40 甲那张表，一行一条；重试的间隔 3、6、12、24、30、30 秒；成了以后再失败从 3 秒重新起；停住以后时间
//! 怎么走都不开；解除以后马上开；后台日志同一个原因不每次都记。原因码和 `on` 回的错误码对得上的那一条在
//! `service/tests/auto.rs`（要用服务里的 `refusal`）。

use super::{Auto, FIRST_MS, LOG_EVERY_MS, MAX_MS, Note, Plan, View};
use crate::scene::{Refused, TooMuch};
use crate::stage::OnError;

const A: u64 = 90001;
const B: u64 = 90002;

fn no_engine() -> OnError {
    OnError::Refused(Refused::NoEngine)
}

fn refused() -> OnError {
    OnError::Refused(Refused::Core {
        method: "venue.session".into(),
        code: "denied".into(),
        message: "no".into(),
    })
}

/// 包起来了，设置里有直播间号：头一次问就开。
#[test]
fn starting_with_a_room_opens_it() {
    let mut auto = Auto::default();
    assert_eq!(auto.plan(0, Some(A), None), Plan::Open(A));
}

/// 对话引擎没有就绪、正忙：3 秒、6 秒、12、24、30、30 秒再试，没到时刻什么都不做，到了就开。
#[test]
fn engine_not_ready_backs_off_by_doubling_up_to_30_seconds() {
    let mut auto = Auto::default();
    let mut now = 0;
    assert_eq!(auto.plan(now, Some(A), None), Plan::Open(A));
    let mut waits = Vec::new();
    for n in 0..6 {
        let why = if n % 2 == 0 {
            no_engine()
        } else {
            OnError::Refused(Refused::Busy)
        };
        auto.failed(now, why);
        let View::Retrying { in_ms, .. } = auto.view(now, Some(A)) else {
            panic!("not retrying");
        };
        waits.push(in_ms);
        assert_eq!(auto.plan(now + in_ms - 1, Some(A), None), Plan::Nothing);
        now += in_ms;
        assert_eq!(auto.plan(now, Some(A), None), Plan::Open(A));
    }
    assert_eq!(waits, [3_000, 6_000, 12_000, 24_000, 30_000, 30_000]);
}

/// 别的原因（核心拒了、禁词超了、弹幕的连接起不来、引擎太旧）：每次都是 30 秒。
/// 判官装不上（`on` 回 `judge_broken`，施工 LV-41 甲）照「别的原因」：每次都是 30 秒，不翻倍。
#[test]
fn a_broken_judge_retries_every_30_seconds() {
    let broken = || OnError::Judge(crate::judge::LoadError::Params(Vec::new()));
    assert_eq!(
        crate::auto::classify(&broken()),
        Some(("judge_broken", false))
    );
    let mut auto = Auto::default();
    assert_eq!(auto.plan(0, Some(90001), None), Plan::Open(90001));
    let note = auto.failed(0, broken());
    assert_eq!(
        note,
        Some(Note {
            code: "judge_broken",
            retry_in_ms: MAX_MS
        })
    );
    for round in 1..=3u64 {
        let at = round * MAX_MS;
        assert_eq!(auto.plan(at - 1, Some(90001), None), Plan::Nothing);
        assert_eq!(auto.plan(at, Some(90001), None), Plan::Open(90001));
        auto.failed(at, broken());
        assert_eq!(
            auto.view(at, Some(90001)),
            View::Retrying {
                in_ms: MAX_MS,
                why: Some(broken())
            }
        );
    }
}

#[test]
fn other_failures_retry_every_30_seconds() {
    for why in [
        refused(),
        OnError::Banned(TooMuch::Words(2001)),
        OnError::Banned(TooMuch::Long(2)),
        OnError::Connect("down".into()),
        OnError::Refused(Refused::TooOldForBanned),
    ] {
        let mut auto = Auto::default();
        let mut now = 0;
        for _ in 0..3 {
            assert_eq!(auto.plan(now, Some(A), None), Plan::Open(A), "{why:?}");
            auto.failed(now, why.clone());
            assert_eq!(auto.plan(now + MAX_MS - 1, Some(A), None), Plan::Nothing);
            now += MAX_MS;
        }
    }
}

/// 成了以后再失败，间隔从 3 秒重新起；中间夹一次别的原因也从 3 秒起。
#[test]
fn a_success_or_another_reason_restarts_the_backoff() {
    let mut auto = Auto::default();
    auto.plan(0, Some(A), None);
    auto.failed(0, no_engine());
    auto.failed(3_000, no_engine());
    let wait = |auto: &Auto, now| match auto.view(now, Some(A)) {
        View::Retrying { in_ms, .. } => in_ms,
        other => panic!("{other:?}"),
    };
    assert_eq!(wait(&auto, 3_000), 6_000);
    auto.opened();
    assert_eq!(auto.plan(9_000, Some(A), Some(A)), Plan::Nothing);
    auto.failed(50_000, no_engine());
    assert_eq!(wait(&auto, 50_000), FIRST_MS);
    auto.failed(53_000, refused());
    assert_eq!(wait(&auto, 53_000), MAX_MS);
    auto.failed(83_000, no_engine());
    assert_eq!(wait(&auto, 83_000), FIRST_MS);
}

/// 开着时设置里的直播间号改成另一个：马上换（开新的，开的那一步会先关旧的）。
#[test]
fn a_new_room_while_on_switches_at_once() {
    let mut auto = Auto::default();
    auto.plan(0, Some(A), None);
    auto.opened();
    assert_eq!(auto.plan(1_000, Some(A), Some(A)), Plan::Nothing);
    assert_eq!(auto.plan(1_500, Some(B), Some(A)), Plan::Open(B));
}

/// 开着时设置里的直播间号清空了：马上关；之后什么都不做、不重试。
#[test]
fn clearing_the_room_while_on_closes_at_once() {
    let mut auto = Auto::default();
    auto.plan(0, Some(A), None);
    auto.opened();
    assert_eq!(auto.plan(1_000, None, Some(A)), Plan::Close);
    for now in [2_000, 60_000, 3_600_000] {
        assert_eq!(auto.plan(now, None, None), Plan::Nothing);
    }
    assert_eq!(auto.view(5_000, None), View::NoRoom);
}

/// 关着、没有被停住时填上了直播间号：马上开，不管之前排着的重试。
#[test]
fn filling_in_a_room_opens_at_once() {
    let mut auto = Auto::default();
    assert_eq!(auto.plan(0, None, None), Plan::Nothing);
    assert_eq!(auto.plan(1_000, Some(A), None), Plan::Open(A));
    auto.failed(1_000, refused());
    assert_eq!(auto.plan(2_000, Some(B), None), Plan::Open(B));
}

/// `miyu live off`：停住以后时间怎么走都不开；`miyu live on`（解除）以后马上开。
#[test]
fn off_pauses_until_on() {
    let mut auto = Auto::default();
    auto.plan(0, Some(A), None);
    auto.opened();
    auto.pause();
    assert!(auto.paused());
    for now in [1_000, 3_000, 30_000, 300_000, 86_400_000] {
        assert_eq!(auto.plan(now, Some(A), None), Plan::Nothing, "{now}");
    }
    assert_eq!(auto.view(1, Some(A)), View::Paused);
    auto.resume();
    assert!(!auto.paused());
    assert_eq!(auto.plan(86_400_001, Some(A), None), Plan::Open(A));
}

/// 停住了、之前还排着一次没开成的：解除以后不等那一次的时刻，马上开。
#[test]
fn resuming_does_not_wait_for_the_old_retry() {
    let mut auto = Auto::default();
    auto.plan(0, Some(A), None);
    auto.failed(0, refused());
    auto.pause();
    auto.resume();
    assert_eq!(auto.plan(1, Some(A), None), Plan::Open(A));
}

/// 停住以后设置里的直播间号改了：解除停住、马上开新的；清空了再填回来也算改了。
#[test]
fn a_changed_room_lifts_the_pause() {
    let mut auto = Auto::default();
    auto.plan(0, Some(A), None);
    auto.pause();
    assert_eq!(auto.plan(10, Some(B), None), Plan::Open(B));
    auto.pause();
    assert_eq!(auto.plan(20, None, None), Plan::Nothing);
    assert_eq!(auto.plan(30, Some(B), None), Plan::Open(B));
}

/// 包起来以前（还没看过设置）就被停住：头一次看到直播间号不算改了，照样停着。
#[test]
fn the_first_look_is_not_a_change() {
    let mut auto = Auto::default();
    auto.pause();
    assert_eq!(auto.plan(0, Some(A), None), Plan::Nothing);
    assert_eq!(auto.view(0, Some(A)), View::Paused);
}

/// `miyu live on <房间号>` 开着别的直播间：设置里的没改，就不去换，也不关；之后关了（不是 `off`）照设置的重新开。
#[test]
fn a_room_given_to_on_is_left_alone() {
    let mut auto = Auto::default();
    auto.plan(0, Some(A), None);
    auto.resume();
    auto.opened();
    for now in [1_000, 60_000] {
        assert_eq!(auto.plan(now, Some(A), Some(B)), Plan::Nothing);
    }
    assert_eq!(auto.plan(61_000, Some(A), None), Plan::Open(A));
    let mut bare = Auto::default();
    assert_eq!(bare.plan(0, None, Some(B)), Plan::Nothing, "no room set");
}

/// 设置里没有直播间号：不开、不重试，时间怎么走都一样；`status` 说没有房间号。
#[test]
fn without_a_room_nothing_happens() {
    let mut auto = Auto::default();
    for now in [0, 3_000, 30_000, 3_600_000] {
        assert_eq!(auto.plan(now, None, None), Plan::Nothing);
    }
    assert_eq!(auto.failed(0, OnError::NoRoom), None);
    assert_eq!(auto.plan(10, None, None), Plan::Nothing);
    assert_eq!(auto.view(10, None), View::NoRoom);
}

/// `status` 的几种：还没试过是马上试、没有原因；没开成的带还有多久和原因。
#[test]
fn the_view_tells_how_long_and_why() {
    let mut auto = Auto::default();
    assert_eq!(
        auto.view(0, Some(A)),
        View::Retrying {
            in_ms: 0,
            why: None
        }
    );
    auto.plan(0, Some(A), None);
    auto.failed(100, no_engine());
    assert_eq!(
        auto.view(1_100, Some(A)),
        View::Retrying {
            in_ms: 2_000,
            why: Some(no_engine())
        }
    );
}

/// 后台日志：同一个原因连着出现时只在头一次和每满 5 分钟记一条；换了原因马上记；成了以后再失败马上记。
#[test]
fn the_same_reason_is_logged_once_every_five_minutes() {
    let mut auto = Auto::default();
    let mut now = 0;
    let mut notes = Vec::new();
    auto.plan(now, Some(A), None);
    while now <= LOG_EVERY_MS + MAX_MS {
        if let Some(note) = auto.failed(now, no_engine()) {
            notes.push((now, note));
        }
        let View::Retrying { in_ms, .. } = auto.view(now, Some(A)) else {
            panic!("not retrying");
        };
        now += in_ms;
    }
    let at: Vec<u64> = notes.iter().map(|(at, _)| *at).collect();
    assert_eq!(at, [0, 315_000], "{notes:?}");
    assert_eq!(
        notes[0].1,
        Note {
            code: "no_engine",
            retry_in_ms: 3_000
        }
    );
    assert_eq!(notes[1].1.retry_in_ms, 30_000);
    let busy = auto.failed(now, OnError::Refused(Refused::Busy));
    assert_eq!(busy.map(|note| note.code), Some("busy"));
    assert_eq!(auto.failed(now + 1, OnError::Refused(Refused::Busy)), None);
    auto.opened();
    assert!(
        auto.failed(now + 2, OnError::Refused(Refused::Busy))
            .is_some()
    );
}

/// 引擎重新就绪了（施工 LV-67）：因为它没就绪在等的马上就试，再不成的接着翻倍；别的原因照旧等。
#[test]
fn an_engine_that_is_back_is_tried_at_once() {
    let mut auto = Auto::default();
    auto.plan(0, Some(A), None);
    auto.failed(0, no_engine());
    auto.failed(3_000, no_engine());
    assert_eq!(auto.plan(3_001, Some(A), None), Plan::Nothing);
    auto.engine_back();
    assert_eq!(auto.plan(3_001, Some(A), None), Plan::Open(A));
    auto.failed(3_001, no_engine());
    assert_eq!(auto.plan(15_000, Some(A), None), Plan::Nothing);
    assert_eq!(auto.plan(15_001, Some(A), None), Plan::Open(A));
    let mut auto = Auto::default();
    auto.plan(0, Some(A), None);
    auto.failed(0, refused());
    auto.engine_back();
    assert_eq!(auto.plan(1, Some(A), None), Plan::Nothing);
}
