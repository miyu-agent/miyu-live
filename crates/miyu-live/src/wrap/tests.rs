//! 字幕断行（施工 LV-44 验收第 3 条）：纯中文照宽度断；中英混排不从单词中间断；上限以前 8 格以内有句读的在它后面断；
//! 0 不断；行首不留空格；一个词自己超过一行的只好切开。

use super::{columns, wrap};

fn widths(text: &str) -> Vec<usize> {
    text.lines()
        .map(|line| line.chars().map(columns).sum())
        .collect()
}

/// 纯中文的长句：每行 10 个字（20 格）一断，最后一行是剩下的。
#[test]
fn plain_chinese_is_cut_by_the_width() {
    let text = "今天的天气非常好我们一起去公园散步然后再去吃一顿好吃的晚饭吧";
    let got = wrap(text, 10);
    assert_eq!(
        got,
        "今天的天气非常好我们\n一起去公园散步然后再\n去吃一顿好吃的晚饭吧"
    );
    assert!(widths(&got).iter().all(|w| *w <= 20));
    assert_eq!(got.replace('\n', ""), text);
}

/// 中英混排：英文单词、数字串不从中间断，整个挪到下一行；两个英文字母算一个汉字。
#[test]
fn english_words_are_not_cut_in_the_middle() {
    let text = "这个游戏叫做Minecraft版本1234567";
    let got = wrap(text, 8);
    assert_eq!(got, "这个游戏叫做\nMinecraft版本\n1234567");
    assert!(widths(&got).iter().all(|w| *w <= 16), "{got}");
    let english = wrap("the quick brown fox jumps over the lazy dog", 6);
    assert_eq!(english, "the quick\nbrown fox\njumps over\nthe lazy dog");
    for line in english.lines() {
        assert!(!line.starts_with(' ') && !line.ends_with(' '), "{line:?}");
    }
}

/// 上限以前 8 格以内有句读：在句读后面断，后面的字挪到下一行；句读离上限太远的不管它，照上限断。
#[test]
fn a_stop_near_the_limit_is_where_it_breaks() {
    let got = wrap("我们先去吃饭，然后去看电影吧", 8);
    assert_eq!(got, "我们先去吃饭，\n然后去看电影吧");
    let far = wrap("好，我们先去吃饭然后去看电影吧", 8);
    assert_eq!(far, "好，我们先去吃饭\n然后去看电影吧");
}

/// 0 不断；短的不断；原来的换行照留。
#[test]
fn zero_or_short_text_is_left_alone() {
    let long = "今天的天气非常好我们一起去公园散步然后再去吃一顿好吃的晚饭吧";
    assert_eq!(wrap(long, 0), long);
    assert_eq!(wrap("短句", 20), "短句");
    assert_eq!(wrap("", 20), "");
    assert_eq!(wrap("第一段\n第二段", 20), "第一段\n第二段");
}

/// 一个词自己就超过一行：只好切开；行首不留空格。
#[test]
fn a_word_longer_than_a_line_is_cut() {
    let got = wrap("看 abcdefghijklmnopqrstuvwxyz", 5);
    assert_eq!(got, "看\nabcdefghij\nklmnopqrst\nuvwxyz");
}

/// 真核心上看到的毛病：宽度 8（一行 16 格）时，行首出现过「，」「。」。
/// 推的过程（`#2: ` 占 4 格，汉字和全角标点各 2 格；到了上限才断，上限以前 8 格以内有句读的在它后面断）：
/// 1. `#2: 经常死机、卡` 正好 16 格，「屏」放不下；最后一个句读「、」在第 14 格，在它后面断，「卡」挪下去。
/// 2. `卡屏、蓝屏之类的` 16 格，下一个字是「，」：收尾标点不放行首，留在这一行末尾（18 格）。
/// 3. `发生种种问题，但是我` 16 格，「又」放不下；「，」在第 12 格、离上限 4 格，在它后面断，「但是我」挪下去。
/// 4. `但是我又解决不了` 16 格，下一个字是「。」：留在这一行（18 格）。
/// 5. `那这个时候就只能` 16 格，「去」放不下；这一行里没有句读，照上限断。
/// 6. `去送休，每次送休` 16 格，「都」放不下；「，」在第 8 格、离上限正好 8 格，在它后面断，「每次送休」挪下去。
/// 7. `每次送休都得花钱` 16 格，下一个字是「，」：留在这一行（18 格）。
/// 8. `花钱也是一个很大` 16 格，「的」放不下；没有句读，照上限断；最后剩 `的问题。`。
#[test]
fn a_closing_mark_never_starts_a_line() {
    let text = "#2: 经常死机、卡屏、蓝屏之类的，发生种种问题，但是我又解决不了。那这个时候就只能去送休，每次送休都得花钱，花钱也是一个很大的问题。";
    let got = wrap(text, 8);
    let want = [
        "#2: 经常死机、",
        "卡屏、蓝屏之类的，",
        "发生种种问题，",
        "但是我又解决不了。",
        "那这个时候就只能",
        "去送休，",
        "每次送休都得花钱，",
        "花钱也是一个很大",
        "的问题。",
    ]
    .join("\n");
    assert_eq!(got, want);
    for line in got.lines() {
        let first = line.chars().next().unwrap_or('x');
        assert!(
            !"，。！？、；：,.!?;:）」』】》〉”’)]".contains(first),
            "{line}"
        );
    }
}

/// 正好排满一行、下一个字是「，」：「，」留在这一行（18 格）。
#[test]
fn a_comma_after_a_full_line_stays() {
    assert_eq!(
        wrap("一二三四五六七八，九十", 8),
        "一二三四五六七八，\n九十"
    );
}

/// 连着两个收尾标点（「？！」「。」」）一起留下。
#[test]
fn several_closing_marks_stay_together() {
    assert_eq!(
        wrap("一二三四五六七八？！九十", 8),
        "一二三四五六七八？！\n九十"
    );
    assert_eq!(
        wrap("一二三四五六七八。」九十", 8),
        "一二三四五六七八。」\n九十"
    );
    // 在句读后面断时，紧跟的右引号也不丢到下一行。
    assert_eq!(wrap("一。」二三四五六", 5), "一。」\n二三四五六");
}

/// 左括号、左引号可以在行首，不受这一条影响。
#[test]
fn opening_marks_may_start_a_line() {
    assert_eq!(
        wrap("一二三四五六七八「九十」", 8),
        "一二三四五六七八\n「九十」"
    );
    assert_eq!(
        wrap("一二三四五六七八（九十）", 8),
        "一二三四五六七八\n（九十）"
    );
}
