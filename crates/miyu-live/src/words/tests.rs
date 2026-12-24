//! 给模型看的字：每一种写法照施工单丙节逐字核对。

use live_event::{MemberTier, Yuan};
use live_sieve::{Category, Digest, Line, Paid, Via, Who};

use super::{INTRO, LOGIN_TOOL, digest, line, yuan};

fn who() -> Who {
    Who {
        id: 1001,
        name: "样本观众甲".into(),
        name_incomplete: false,
        streamer: false,
        moderator: false,
        member: None,
        badge: None,
    }
}

fn paid(amount: u64, what: Paid, text: &str, removed: bool) -> Line {
    Line {
        who: who(),
        text: text.into(),
        text_removed: removed,
        category: Category::Paid {
            amount: Yuan::from_milli(amount),
            what,
        },
        via: Via::Free,
        at: 0,
    }
}

/// 金额：元，最多一位小数，整数不带小数点。
#[test]
fn amounts_are_yuan_with_at_most_one_decimal() {
    for (milli, want) in [
        (30_000, "30"),
        (100, "0.1"),
        (1_000, "1"),
        (1_500, "1.5"),
        (1_050, "1.1"),
        (1_040, "1"),
        (0, "0"),
        (99_950, "100"),
    ] {
        assert_eq!(yuan(Yuan::from_milli(milli)), want, "{milli}");
    }
}

/// 礼物、醒目留言（文字在和被拿掉）、上舰（一个月和几个月）、弹幕原文。
#[test]
fn each_paid_kind_and_chat_is_written_as_the_order_says() {
    let gift = paid(
        3_000,
        Paid::Gift {
            name: "小花花".into(),
            count: 3,
        },
        "",
        false,
    );
    assert_eq!(line(&gift), "(gift: 小花花 x3, 3 yuan)");
    let sc = paid(30_000, Paid::SuperChat, "主播晚上好", false);
    assert_eq!(line(&sc), "(paid message, 30 yuan) 主播晚上好");
    let withheld = paid(50_000, Paid::SuperChat, "", true);
    assert_eq!(
        line(&withheld),
        "(paid message, 50 yuan; the text was withheld)"
    );
    let one = paid(
        138_000,
        Paid::Membership {
            tier: MemberTier::Captain,
            months: 1,
        },
        "",
        false,
    );
    assert_eq!(line(&one), "(membership: captain, 1 month, 138 yuan)");
    let three = paid(
        5_994_000,
        Paid::Membership {
            tier: MemberTier::Admiral,
            months: 3,
        },
        "",
        false,
    );
    assert_eq!(line(&three), "(membership: admiral, 3 months, 5994 yuan)");
    let top = paid(
        19_998_000,
        Paid::Membership {
            tier: MemberTier::Governor,
            months: 1,
        },
        "",
        false,
    );
    assert_eq!(line(&top), "(membership: governor, 1 month, 19998 yuan)");
    let chat = Line {
        category: Category::Plain,
        via: Via::Plain,
        ..paid(0, Paid::SuperChat, "今天唱什么歌？", false)
    };
    assert_eq!(line(&chat), "今天唱什么歌？");
}

/// 两种摘要。
#[test]
fn digests_are_written_as_the_order_says() {
    let echo = Digest::Echo {
        text: "哈哈哈".into(),
        people: 7,
        messages: 9,
    };
    assert_eq!(digest(&echo), "(7 viewers sent) 哈哈哈");
    let small = Digest::SmallGifts {
        names: vec!["样本观众甲".into(), "样***".into()],
        people: 4,
        count: 6,
        total: Yuan::from_milli(600),
    };
    assert_eq!(
        digest(&small),
        "(small gifts from 样本观众甲, 样***; 4 viewers in total)"
    );
    let nameless = Digest::SmallGifts {
        names: Vec::new(),
        people: 3,
        count: 3,
        total: Yuan::from_milli(300),
    };
    assert_eq!(digest(&nameless), "(small gifts; 3 viewers in total)");
}

/// 施工单 `order` 里 `heading` 那一节（到下一个标题为止）唯一的 `text` 代码块。
fn text_block<'a>(order: &'a str, heading: &str) -> &'a str {
    let start = order.find(&format!("\n{heading}\n")).unwrap() + heading.len() + 2;
    let section = &order[start..];
    let section = &section[..section.find("\n#").unwrap_or(section.len())];
    let blocks: Vec<&str> = section
        .split("\n```text\n")
        .skip(1)
        .map(|rest| &rest[..rest.find("\n```\n").unwrap()])
        .collect();
    assert_eq!(blocks.len(), 1, "{heading}");
    blocks[0]
}

/// 固定的字和施工单的引文一字不差（施工单和代码同一个提交，改一边这里就红）。直播的说明是第八版（施工 LV-71）：和
/// LV-71「第八版全文」那一节唯一的 `text` 代码块相同；把 LV-71「改什么」那一节唯一的 `text` 代码块（加的两句）连同前面的
/// 一个空格去掉，和 LV-61「第七版全文」那一节的相同，两句紧接在「Talking with chat …」那一句后面。第七版照旧是 LV-32
/// （第六版）「改什么」那一节的加上 LV-61 甲那一节的三句，三句紧接在第四句后面。工具的说明照 LV-10 第三节丙。
#[test]
fn the_fixed_texts_are_verbatim_from_the_order() {
    let lv10 = include_str!("../../../../docs/construction/LV-10-直播包.md");
    let lv32 = include_str!("../../../../docs/construction/LV-32-直播说明第六版.md");
    let lv61 = include_str!(
        "../../../../docs/construction/LV-61-长的活交给后台的子代理、思考程度并进来.md"
    );
    let lv71 = include_str!("../../../../docs/construction/LV-71-主播回过的弹幕不用再回.md");
    let after = |text: &str, sentence: &str, added: &str| {
        let at = text.find(sentence).unwrap() + sentence.len();
        format!("{} {added}{}", &text[..at], &text[at..])
    };
    assert_eq!(INTRO, text_block(lv71, "## 第八版全文"), "INTRO");
    let seventh = text_block(lv61, "## 第七版全文");
    let two = text_block(lv71, "## 改什么");
    assert_eq!(
        INTRO,
        after(seventh, "whether or not they are addressed to you.", two),
        "the seventh version with the two sentences after the one about talking with chat"
    );
    assert_eq!(INTRO.replacen(&format!(" {two}"), "", 1), seventh);
    let sixth = text_block(lv32, "## 改什么");
    let three = text_block(lv61, "### 甲、直播的说明第七版");
    assert_eq!(
        seventh,
        after(sixth, "wait until it ends.", three),
        "the sixth version with the three sentences after the fourth"
    );
    assert_eq!(seventh.replacen(&format!(" {three}"), "", 1), sixth);
    assert!(lv10.contains(&format!("\n> {LOGIN_TOOL}\n")), "LOGIN_TOOL");
    assert_eq!(INTRO.len(), 2525);
}
