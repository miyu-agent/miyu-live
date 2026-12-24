//! 切句和换段的时刻（施工 LV-78）：标点后面切、太宽的再切、太短的并起来，英文单词、网址、版本号、数字和单位不切开；接
//! 起来就是原文；时刻照分量，太短的一段把后面的往后推。

use super::{LEAST_MS, WIDEST, cols, shown, split, timeline, weight};

/// 切出来的几段显示的样子；顺便核对接起来是原文、都不超过上限。
fn cut(text: &str) -> Vec<String> {
    let pieces = split(text, 0);
    assert_eq!(pieces.concat(), text);
    for piece in &pieces {
        assert!(cols(piece) <= 32, "{piece:?} in {pieces:?}");
    }
    pieces
        .iter()
        .map(|piece| shown(piece).to_string())
        .collect()
}

/// 长的、带逗号分号的：每个标点后面切，段末的「，。、；：」不显示，「？！」留着。
#[test]
fn a_long_sentence_is_cut_after_its_marks() {
    assert_eq!(
        cut(
            "这个状态栏我刚才看了一下，图标之间确实有点挤；要不把间距改成八个像素？改完再看看效果！"
        ),
        [
            "这个状态栏我刚才看了一下",
            "图标之间确实有点挤",
            "要不把间距改成八个像素？",
            "改完再看看效果！"
        ]
    );
}

/// 没有标点的一长串：切成差不多宽的几段，每段不超过 16 个汉字。
#[test]
fn a_long_run_without_marks_is_cut_evenly() {
    let got = cut("今天的天气非常好我们一起去公园散步然后再去吃一顿好吃的晚饭吧最后回家休息");
    let widths: Vec<usize> = got.iter().map(|part| cols(part)).collect();
    assert_eq!(widths, [24, 24, 24], "{got:?}");
    // 正好 16 个字的不切；多一个逗号也不切。
    assert_eq!(cut("一二三四五六七八九十一二三四五六，").len(), 1);
    assert_eq!(cut("一二三四五六七八九十一二三四五六七").len(), 2);
}

/// 中英夹杂：不切开单词，切在中英文交界、空格处。
#[test]
fn mixed_text_is_cut_between_the_scripts() {
    assert_eq!(
        cut("我觉得直接用 Rust 重写这个小工具会比继续修补 Python 脚本更省时间一点"),
        [
            "我觉得直接用 Rust",
            "重写这个小工具会比继续修补",
            "Python 脚本更省时间一点"
        ]
    );
}

/// 版本号、小数、时刻、数字和单位：里面的点不切，单位跟着数字。
#[test]
fn versions_and_units_stay_whole() {
    assert_eq!(
        cut("Zorin OS 18.2 要到 2026年4月 才发布，下载大概 3.5 GB，十分钟以内能装完"),
        [
            "Zorin OS 18.2 要到",
            "2026年4月 才发布",
            "下载大概 3.5 GB",
            "十分钟以内能装完"
        ]
    );
    for whole in [
        "18.2.1", "10:30", "3：30", "1,000", "第3集", "50%", "120 帧", "15分钟",
    ] {
        // 前后都是汉字、宽度正好要切：数字那一截总在同一段里。
        for lead in 10..20 {
            let text = format!("{}{whole}{}", "啊".repeat(lead), "哦".repeat(12));
            let got = cut(&text);
            let whole = whole.trim_end_matches(" 帧");
            assert!(got.iter().any(|part| part.contains(whole)), "{got:?}");
        }
    }
}

/// 网址不切；自己就超过一段的只好切开。
#[test]
fn addresses_stay_whole_unless_too_long() {
    assert_eq!(
        cut("去 zorin.com 下载就行，说明在 https://help.zorin.com/docs 里面"),
        [
            // 「说明在」太短，和后面的放不下一段，并进前面。
            "去 zorin.com 下载就行，说明在",
            "https://help.zorin.com/docs 里面"
        ]
    );
    let long = "https://example.com/a/very/long/path/that/never/ends/at/all.html";
    assert_eq!(cut(long).concat(), long);
}

/// 引号：右引号跟着前面的字，左引号跟着后面的字，段末的引号留着。
#[test]
fn quotes_stay_with_their_words() {
    assert_eq!(
        cut("他说「先等一下。」然后就走了，留下一句“回头再聊”就没有消息了"),
        [
            "他说「先等一下。」",
            "然后就走了",
            "留下一句“回头再聊”就没有消息了"
        ]
    );
    for lead in 10..20 {
        for part in cut(&format!(
            "{}“回头再聊”{}",
            "啊".repeat(lead),
            "哦".repeat(12)
        )) {
            assert!(!part.starts_with('”') && !part.ends_with('“'), "{part}");
        }
    }
}

/// 全是英文的：半角标点后面有空白才切，不切开单词。
#[test]
fn an_english_sentence_is_cut_at_words() {
    assert_eq!(
        cut(
            "Well, that build finished in ten minutes. Don't touch the config; it works on my machine!"
        ),
        [
            "Well, that build finished",
            "in ten minutes",
            "Don't touch the config",
            "it works on my machine!"
        ]
    );
}

/// 很短的一句是一段；太短的几截并起来；只有标点的不单独成段。
#[test]
fn short_pieces_are_joined() {
    assert_eq!(cut("嗯。"), ["嗯"]);
    assert_eq!(cut("好，那我们开始吧。"), ["好，那我们开始吧"]);
    assert_eq!(
        cut("这个功能我明天再看，好吗？"),
        ["这个功能我明天再看，好吗？"]
    );
    assert_eq!(cut("真的假的……？！不会吧"), ["真的假的……？！不会吧"]);
    assert_eq!(cut("，你好"), ["你好"]);
    assert!(split("", 0).is_empty());
}

/// 设置里的宽度比 16 小的照它，比它大的、0 照 16。
#[test]
fn the_width_setting_only_makes_it_narrower() {
    let text = "一二三四五六七八九十一二三四五六七八九十";
    assert_eq!(split(text, 0), split(text, WIDEST));
    assert_eq!(split(text, 40), split(text, WIDEST));
    for width in 1..WIDEST {
        let limit = usize::try_from(width).unwrap() * 2;
        assert!(split(text, width).iter().all(|part| cols(part) <= limit));
    }
}

/// 字的分量：汉字、数字一个一份，英文照字母数、至少一份，缩写每个字母一份；句中、句末的标点；网址里的点不算停顿。
#[test]
fn the_weight_of_words_and_marks() {
    for (text, want) in [
        ("你好", 200),
        ("2026", 400),
        ("18.2", 400),
        ("a", 100),
        ("is", 100),
        ("minutes", 315),
        ("GPU", 300),
        ("好，", 300),
        ("好。", 230),
        ("好……", 230),
        ("好？！", 230),
        ("zorin.com", 225 + 135),
        ("Hello, 你好！", 225 + 200 + 200 + 130),
        ("「」 ", 0),
    ] {
        assert_eq!(weight(text), want, "{text}");
    }
}

/// 时刻照前面念过的分量分；没说念多久的照音节数估。
#[test]
fn the_times_follow_the_weights() {
    // 八个字加逗号 10，八个字加逗号 10，八个字加句号 9.3：一共 29.3 份。
    let text = "一二三四五六七八，一二三四五六七八，一二三四五六七八。";
    let times = |duration| -> Vec<u64> {
        timeline(text, 0, duration)
            .into_iter()
            .map(|(at, _)| at)
            .collect()
    };
    assert_eq!(times(Some(2_930)), [0, 1_000, 2_000]);
    assert_eq!(times(Some(29_300)), [0, 10_000, 20_000]);
    assert_eq!(times(None), [0, 2_500, 5_000]);
    // 念得太快：每段至少 500 毫秒，后面的往后推。
    assert_eq!(times(Some(300)), [0, LEAST_MS, 2 * LEAST_MS]);
}
