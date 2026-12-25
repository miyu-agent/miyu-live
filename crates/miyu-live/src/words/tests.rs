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

/// 施工单 `order` 里 `heading` 那一节（到下一个标题为止）的几个 `text` 代码块，照先后。
fn text_blocks<'a>(order: &'a str, heading: &str) -> Vec<&'a str> {
    let start = order.find(&format!("\n{heading}\n")).unwrap() + heading.len() + 2;
    let section = &order[start..];
    let section = &section[..section.find("\n#").unwrap_or(section.len())];
    section
        .split("\n```text\n")
        .skip(1)
        .map(|rest| &rest[..rest.find("\n```\n").unwrap()])
        .collect()
}

/// 那一节唯一的 `text` 代码块。
fn text_block<'a>(order: &'a str, heading: &str) -> &'a str {
    let blocks = text_blocks(order, heading);
    assert_eq!(blocks.len(), 1, "{heading}");
    blocks[0]
}

/// 第九版换掉的那一句（第八版里关于画面的，施工 LV-77「改什么」第 2 条引的原文）。
const NOT_THE_PICTURE: &str = "Nothing else from the stream reaches you: not the picture, not the game or program on screen, not any other sound, so what is happening there is known to you only as far as the lines in this session tell it.";

/// 第十版换掉的那一句（第九版里讲主播回过的弹幕的，语音仓库施工 LV-91）。
const ALREADY_ANSWERED: &str =
    "A message the streamer has already answered is usually left without another reply.";

/// 第十一版换掉的两句，和换成的（语音仓库施工 LV-91）：登记簿里第十一版照这个先后各引一遍。
const ELEVENTH: [(&str, &str); 2] = [
    (
        "Every word of a reply is spoken, notes to yourself included.",
        "Only the first paragraph of a reply is spoken. Every word of it is spoken, notes to yourself included.",
    ),
    (
        "The streamer answers chat too, out loud, and those answers appear in this session as the streamer's lines.",
        "The streamer answers chat too, out loud.",
    ),
];

/// 第十二版换掉的五处，和换成的（语音仓库施工 LV-91）：登记簿里第十二版照这个先后各引一遍。
const TWELFTH: [(&str, &str); 5] = [
    (
        "A question that was answered a moment ago gets a few words the second time, not the same sentence again.",
        "A question you answered a moment ago gets a few words when asked again, not the same sentence.",
    ),
    (
        "The streamer answers chat too, out loud. Messages about the streamer themself",
        "Messages about the streamer themself",
    ),
    (
        "A message the streamer has already answered is usually left without another reply; one they let pass is yours later if you can help.",
        "A message the streamer has answered out loud is finished: you say nothing about it, no repeat, addition, agreement or mention that they answered. One they let pass is yours if you can help.",
    ),
    (
        "With nothing new to add, you stay silent.",
        "With nothing new to say, you stay silent.",
    ),
    (
        "On a stream the sender of a gift or paid message is thanked by name.",
        "The sender of a gift or paid message is thanked by name, also when the streamer answered it.",
    ),
];

/// 第十三版换掉的四处，和换成的（语音仓库施工 LV-91）：登记簿里第十三版照这个先后各引一遍。
const THIRTEENTH: [(&str, &str); 4] = [
    (
        "A message the streamer has answered out loud is finished:",
        "A message the streamer has answered out loud, even partly or indirectly, is finished:",
    ),
    (
        "The sender of a gift or paid message is thanked by name, also when the streamer answered it.",
        "A gift or paid message is thanked by name, with only the thanks if the streamer answered it.",
    ),
    (
        "Talking with chat is the main part of what you do on the stream:",
        "Talking with chat is the main part of what you do:",
    ),
    (
        "On a stream, work that takes more than a moment is usually handed to a subagent.",
        "Work that takes more than a moment is usually handed to a subagent.",
    ),
];

/// 固定的字和施工单的引文一字不差（施工单和代码同一个提交，改一边这里就红）。直播的说明是第十三版：第十二版只换了
/// [`THIRTEENTH`] 那四处，第十二版是第十一版只换了 [`TWELFTH`] 那五处，第十一版是第十版只换了 [`ELEVENTH`] 那两句；第十版是第九版（施工 LV-77）只把 [`ALREADY_ANSWERED`] 换成登记簿里第十版引的那一段。第九版和
/// LV-77「第九版全文」那一节唯一的 `text` 代码块相同；和 LV-71「第八版全文」只有两处不同，照 LV-77「改什么」那一节的两个
/// `text` 代码块：头一个接在第四句后面，后一个换掉关于画面的那一句。再往前几版照旧一版接一版地核对：第八版是第七版加 LV-71
/// 的两句，第七版是 LV-32（第六版）加 LV-61 甲的三句。工具的说明照 LV-10 第三节丙。
#[test]
fn the_fixed_texts_are_verbatim_from_the_order() {
    let lv10 = include_str!("../../../../docs/construction/LV-10-直播包.md");
    let lv32 = include_str!("../../../../docs/construction/LV-32-直播说明第六版.md");
    let lv61 = include_str!(
        "../../../../docs/construction/LV-61-长的活交给后台的子代理、思考程度并进来.md"
    );
    let lv71 = include_str!("../../../../docs/construction/LV-71-主播回过的弹幕不用再回.md");
    let lv77 = include_str!("../../../../docs/construction/LV-77-直播的说明第九版.md");
    let after = |text: &str, sentence: &str, added: &str| {
        assert_eq!(text.matches(sentence).count(), 1, "{sentence}");
        text.replace(sentence, &format!("{sentence} {added}"))
    };
    let fourth = "wait until it ends.";
    let ledger = include_str!("../../../../docs/prompt-ledger.md");
    let ninth_whole = text_block(lv77, "## 第九版全文");
    let quoted = ledger.split_once("**第十版**：").unwrap().1;
    let quoted = quoted.split_once('「').unwrap().1;
    let tenth = quoted.split_once('」').unwrap().0;
    assert_eq!(ninth_whole.matches(ALREADY_ANSWERED).count(), 1);
    let mut whole = ninth_whole.replace(ALREADY_ANSWERED, tenth);
    let thirteenth = ledger.split_once("**第十三版**：").unwrap().1;
    let (thirteenth, twelfth) = thirteenth.split_once("**第十二版**：").unwrap();
    let (twelfth, eleventh) = twelfth.split_once("**第十一版**：").unwrap();
    let eleventh = eleventh.split_once("**第十版**：").unwrap().0;
    let versions = [
        (eleventh, &ELEVENTH[..]),
        (twelfth, &TWELFTH[..]),
        (thirteenth, &THIRTEENTH[..]),
    ];
    for (quoted, changes) in versions {
        for (old, new) in changes {
            assert_eq!(whole.matches(old).count(), 1, "{old}");
            assert!(quoted.contains(&format!("「{old}」换成「{new}」")), "{new}");
            whole = whole.replace(old, new);
        }
    }
    assert_eq!(INTRO, whole, "INTRO");
    let eighth = text_block(lv71, "## 第八版全文");
    let changes = text_blocks(lv77, "## 改什么");
    assert_eq!(changes.len(), 2);
    assert!(lv77.contains(&format!("「{NOT_THE_PICTURE}」")));
    assert_eq!(eighth.matches(NOT_THE_PICTURE).count(), 1);
    let last = text_block(lv77, "## 发布以前又加的一句（2026-12-24）");
    let ninth = after(eighth, fourth, changes[0]).replace(NOT_THE_PICTURE, changes[1]);
    assert_eq!(
        ninth_whole,
        after(&ninth, "usually left without another reply.", last),
        "the eighth version with one passage added, one sentence replaced and two sentences added"
    );
    let seventh = text_block(lv61, "## 第七版全文");
    let two = text_block(lv71, "## 改什么");
    assert_eq!(
        eighth,
        after(seventh, "whether or not they are addressed to you.", two),
        "the seventh version with the two sentences after the one about talking with chat"
    );
    let sixth = text_block(lv32, "## 改什么");
    let three = text_block(lv61, "### 甲、直播的说明第七版");
    assert_eq!(
        seventh,
        after(sixth, fourth, three),
        "the sixth version with the three sentences after the fourth"
    );
    assert!(lv10.contains(&format!("\n> {LOGIN_TOOL}\n")), "LOGIN_TOOL");
    assert_eq!(INTRO.len(), 4093);
    // 核心的 `session.note` 一块最多 4 KiB。
    assert!(INTRO.len() <= 4096);
}
