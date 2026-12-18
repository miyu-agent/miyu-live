//! 照先后交出去（施工 LV-35 验收第 1 条）：后面的先判完时等着前面的；前面的判下来不接时后面的马上交；中间夹着不接的；
//! 清空以后再来的从头开始，清空以前的序号再判完也不交。

use super::Lineup;

fn three() -> Lineup<&'static str> {
    let mut lineup = Lineup::default();
    lineup.note(11, "一");
    lineup.note(12, "二");
    lineup.note(13, "三");
    lineup
}

/// 第二、三条先判完要接，第一条还没判完：一条都不交；第一条判完要接，三条照 1、2、3 交。
#[test]
fn later_lines_wait_for_the_first() {
    let mut lineup = three();
    assert_eq!(lineup.settle(13, true), Vec::<&str>::new());
    assert_eq!(lineup.settle(12, true), Vec::<&str>::new());
    assert_eq!(lineup.len(), 3);
    assert_eq!(lineup.settle(11, true), ["一", "二", "三"]);
    assert!(lineup.is_empty());
}

/// 第一条判下来不接：已经判完要接的第二、三条马上照先后交，第一条不交。
#[test]
fn a_refused_first_line_lets_the_rest_go() {
    let mut lineup = three();
    assert_eq!(lineup.settle(12, true), Vec::<&str>::new());
    assert_eq!(lineup.settle(13, true), Vec::<&str>::new());
    assert_eq!(lineup.settle(11, false), ["二", "三"]);
    assert!(lineup.is_empty());
}

/// 中间夹着不接的：第一条接了马上交；第二条不接、第三条还没判完时什么都不交；第三条判完要接再交。
#[test]
fn a_refused_line_in_the_middle_is_skipped() {
    let mut lineup = three();
    assert_eq!(lineup.settle(11, true), ["一"]);
    assert_eq!(lineup.settle(12, false), Vec::<&str>::new());
    assert_eq!(lineup.len(), 1);
    assert_eq!(lineup.settle(13, true), ["三"]);

    let mut lineup = three();
    assert_eq!(lineup.settle(13, true), Vec::<&str>::new());
    assert_eq!(lineup.settle(12, false), Vec::<&str>::new());
    assert_eq!(lineup.settle(11, true), ["一", "三"]);
}

/// 后面的判完要接、前面的还没判完时又记了一条：新的排在最后，照样等前面的。
#[test]
fn a_line_noted_later_queues_behind() {
    let mut lineup = Lineup::default();
    lineup.note(11, "一");
    lineup.note(12, "二");
    assert_eq!(lineup.settle(12, true), Vec::<&str>::new());
    lineup.note(13, "三");
    assert_eq!(lineup.settle(13, true), Vec::<&str>::new());
    assert_eq!(lineup.settle(11, true), ["一", "二", "三"]);
}

/// 清空以后：清空以前记的序号再判完，什么都不交；再来的从头开始，不等清空以前的。认不得的序号、判过两次的不改什么。
#[test]
fn clearing_starts_over() {
    let mut lineup = three();
    assert_eq!(lineup.settle(12, true), Vec::<&str>::new());
    lineup.clear();
    assert!(lineup.is_empty());
    assert_eq!(lineup.settle(11, true), Vec::<&str>::new());
    lineup.note(21, "四");
    lineup.note(22, "五");
    assert_eq!(lineup.settle(12, true), Vec::<&str>::new());
    assert_eq!(lineup.settle(22, true), Vec::<&str>::new());
    assert_eq!(lineup.settle(99, true), Vec::<&str>::new());
    assert_eq!(lineup.settle(21, true), ["四", "五"]);
    assert_eq!(lineup.settle(21, true), Vec::<&str>::new());
}
