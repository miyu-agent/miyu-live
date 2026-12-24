//! 在不在播的状态机（施工 LV-64）：连上时读到的、开播、下播、10 秒里又开播、人手动开的、读不到的。

use super::{Air, Heard, Plan, SETTLE_MS, View};
use crate::scene::Refused;
use crate::stage::OnError;

/// 自己连的、还没连上：不交，`status` 说还不知道。
#[test]
fn before_the_first_connection_nothing_is_handed() {
    let air = Air::waiting();
    assert_eq!(air.plan(0), Plan::Nothing);
    assert!(!air.wanted(0));
    assert_eq!(air.view(), View::Checking);
}

/// 连上时读到没在播：不交；之后开播：交；读不到的当成在播。
#[test]
fn not_live_waits_and_live_or_unknown_hands_over() {
    let mut air = Air::waiting();
    air.heard(5, Heard::from_room(Some(false)));
    assert_eq!(air.plan(5), Plan::Nothing);
    assert_eq!(air.plan(5 + 10 * SETTLE_MS), Plan::Nothing);
    assert_eq!(air.view(), View::Waiting);
    air.heard(100, Heard::Live);
    assert_eq!(air.plan(100), Plan::Hand);
    assert_eq!(air.view(), View::Live);
    let mut unknown = Air::waiting();
    unknown.heard(0, Heard::from_room(None));
    assert_eq!(unknown.plan(0), Plan::Hand);
    assert_eq!(unknown.view(), View::Unknown);
    let mut live = Air::waiting();
    live.heard(0, Heard::from_room(Some(true)));
    assert_eq!(live.plan(0), Plan::Hand);
}

/// 交着的时候下播：10 秒以内照样交着、弹幕照收，到 10 秒关；关了以后不再交。
#[test]
fn a_live_end_closes_after_the_settle_time() {
    let mut air = Air::waiting();
    air.heard(0, Heard::Live);
    air.set_handed(true);
    air.heard(1_000, Heard::Off);
    assert_eq!(air.plan(1_000 + SETTLE_MS - 1), Plan::Nothing);
    assert!(air.wanted(1_000 + SETTLE_MS - 1));
    assert_eq!(air.view(), View::Live);
    // 又来一次下播：从头一次算，不往后挪。
    air.heard(5_000, Heard::Off);
    assert_eq!(air.plan(1_000 + SETTLE_MS), Plan::Close);
    air.set_handed(false);
    assert_eq!(air.plan(1_000 + SETTLE_MS), Plan::Nothing);
    assert!(!air.wanted(1_000 + SETTLE_MS));
    assert_eq!(air.view(), View::Waiting);
}

/// 下播以后 10 秒里又开播（或者重连读到在播、读不到）：不算下过播，场景不关。
#[test]
fn a_live_start_within_the_settle_time_keeps_the_scene() {
    for again in [Heard::Live, Heard::Unknown] {
        let mut air = Air::waiting();
        air.heard(0, Heard::Live);
        air.set_handed(true);
        air.heard(1_000, Heard::Off);
        air.heard(1_000 + SETTLE_MS - 1, again);
        for now in [1_000 + SETTLE_MS, 1_000 + 100 * SETTLE_MS] {
            assert_eq!(air.plan(now), Plan::Nothing, "{again:?}");
        }
    }
}

/// 人手动开的：没在播、下播都交着；`status` 说手动开的。
#[test]
fn forced_stays_handed_whatever_the_room_says() {
    let mut air = Air::forced();
    assert_eq!(air.plan(0), Plan::Nothing);
    air.heard(0, Heard::Off);
    assert_eq!(air.plan(100 * SETTLE_MS), Plan::Nothing);
    assert!(air.wanted(100 * SETTLE_MS));
    assert_eq!(air.view(), View::Forced);
    let mut waiting = Air::waiting();
    waiting.heard(0, Heard::Off);
    waiting.force();
    assert!(waiting.is_forced());
    assert_eq!(waiting.plan(0), Plan::Hand);
}

/// 测试可以换掉 10 秒。
#[test]
fn the_settle_time_can_be_changed_in_tests() {
    let mut air = Air::waiting().settle(0);
    air.heard(0, Heard::Live);
    air.set_handed(true);
    air.heard(7, Heard::Off);
    assert_eq!(air.plan(7), Plan::Close);
}

fn no_engine() -> OnError {
    OnError::Refused(Refused::NoEngine)
}

/// 场景丢了（施工 LV-67）：该交着的马上重交；重交不成的等 3 秒、6 秒；引擎重新就绪的马上就试；交成了从头算。
#[test]
fn a_lost_scene_is_handed_over_again_at_the_retry_pace() {
    let mut air = Air::forced();
    let time = air.handed_time().unwrap();
    assert!(air.lose(time));
    assert!(air.is_lost());
    assert_eq!((air.handed_time(), air.plan(0)), (None, Plan::Hand));
    assert!(air.takes(0), "chat is still recorded");
    let note = air.not_handed(0, no_engine()).unwrap();
    assert_eq!((note.code, note.retry_in_ms), ("no_engine", 3_000));
    assert_eq!(air.plan(2_999), Plan::Nothing);
    assert_eq!(air.plan(3_000), Plan::Hand);
    assert_eq!(air.not_handed(3_000, no_engine()), None, "said already");
    assert_eq!(air.plan(8_999), Plan::Nothing);
    air.engine_back();
    assert_eq!(air.plan(3_001), Plan::Hand);
    air.set_handed(true);
    assert!(!air.is_lost());
    assert_eq!(air.plan(3_001), Plan::Nothing);
    let refused = OnError::Refused(Refused::Busy);
    let time = air.handed_time().unwrap();
    assert!(air.lose(time));
    assert_eq!(air.not_handed(0, refused).unwrap().retry_in_ms, 3_000);
    air.engine_back();
    assert_eq!(air.plan(1), Plan::Nothing, "busy is not about being ready");
}

/// 问引擎的那一下里别处已经重交过、关过的，答回来的「没有场景」不算。
#[test]
fn an_answer_from_before_the_scene_was_handed_over_again_does_not_count() {
    let mut air = Air::forced();
    let asked_at = air.handed_time().unwrap();
    air.set_handed(true);
    assert!(!air.lose(asked_at));
    assert!(air.is_handed());
    let asked_at = air.handed_time().unwrap();
    air.set_handed(false);
    assert!(!air.lose(asked_at));
    assert!(!air.is_lost());
}

/// 丢了的时候没在播：不接回去。
#[test]
fn a_lost_scene_stays_away_while_not_live() {
    let mut air = Air::waiting();
    air.heard(0, Heard::Live);
    air.set_handed(true);
    air.heard(5, Heard::Off);
    let time = air.handed_time().unwrap();
    assert!(air.lose(time));
    assert_eq!(air.plan(6), Plan::Nothing);
    assert!(!air.takes(6));
    assert_eq!(air.plan(5 + SETTLE_MS), Plan::Nothing);
    air.heard(20_000, Heard::Live);
    assert_eq!(air.plan(20_000), Plan::Hand);
}

/// 下播正好在交场景的那一会儿到（还没记下交了）：交好以后从听到的那一刻起等满才关；这当中又开播的不关。
#[test]
fn an_end_heard_while_handing_over_still_waits() {
    for back in [true, false] {
        let mut air = Air::waiting();
        air.heard(0, Heard::Live);
        assert_eq!(air.plan(0), Plan::Hand);
        air.heard(100, Heard::Off);
        assert_eq!(air.plan(101), Plan::Nothing, "not handed over yet");
        air.set_handed(true);
        assert_eq!(air.plan(102), Plan::Nothing);
        assert_eq!(air.plan(99 + SETTLE_MS), Plan::Nothing);
        if back {
            air.heard(5_000, Heard::Live);
            assert_eq!(air.plan(100 + SETTLE_MS), Plan::Nothing);
        } else {
            assert_eq!(air.plan(100 + SETTLE_MS), Plan::Close);
        }
    }
}
