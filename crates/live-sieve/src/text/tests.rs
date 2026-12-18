//! 文字：归一按字符处理（中文、全角标点、表情符号结尾都不能出错），找词不分大小写、空的词忽略。

use super::{Words, clip, is_question, normalize};

fn words(list: &[&str]) -> Words {
    Words::new(&list.iter().map(|w| (*w).to_string()).collect::<Vec<_>>())
}

#[test]
fn normalize_strips_ends_lowercases_folds_width_and_squeezes_repeats() {
    assert_eq!(normalize("  主播好！！！ "), "主播好");
    assert_eq!(normalize("【主播好】"), "主播好");
    assert_eq!(normalize("ＨＥＬＬＯ　Ｗｏｒｌｄ！"), "hello world");
    assert_eq!(normalize("哈哈哈哈哈哈"), "哈哈");
    assert_eq!(normalize("666666"), "66");
    assert_eq!(normalize("好好"), "好好", "两个不压");
    // 中间的标点不去，只去首尾；全角的逗号转成了半角。
    assert_eq!(normalize("…你好，世界。"), "你好,世界");
    assert_eq!(normalize("「你好、世界」"), "你好、世界");
    // 全角的问号先转成半角，再当标点去掉。
    assert_eq!(normalize("吃了吗？"), "吃了吗");
    // 表情符号不是标点，留着；结尾的表情前面的字照样压。
    assert_eq!(normalize("冲冲冲冲😀"), "冲冲😀");
    assert_eq!(normalize("太好了😀😀😀😀"), "太好了😀😀");
    assert_eq!(normalize("ABC~~~"), "abc");
}

#[test]
fn punctuation_only_is_not_merged_with_other_punctuation() {
    assert_eq!(normalize("？？？？"), "??");
    assert_eq!(normalize("。。。"), "。。");
    assert_ne!(normalize("？？？"), normalize("！！！"));
    assert_eq!(normalize("   "), "");
}

#[test]
fn full_and_half_width_and_case_end_up_the_same() {
    let forms = ["ＧＧ！", "gg", "GG!!!", " Gg ", "ｇｇｇｇ"];
    for form in forms {
        assert_eq!(normalize(form), "gg", "{form}");
    }
}

#[test]
fn words_match_by_containing_ignoring_case_and_skip_empty_ones() {
    let banned = words(&["", "  ", "BadWord", "坏词"]);
    assert!(banned.hit(&"this has a badword in it".to_lowercase()));
    assert!(banned.hit(&"带坏词的😀".to_lowercase()));
    assert!(!banned.hit(&"干净的话".to_lowercase()));
    assert!(!banned.hit(""), "空的词不能什么都命中");
    assert!(!words(&[""]).hit("随便什么"));
    let names = words(&["小助", "Helper"]);
    assert!(names.hit(&"HELPER你好".to_lowercase()));
    assert!(names.hit("小助在吗"));
}

#[test]
fn questions_have_question_marks_or_question_words() {
    let q = words(&["吗", "怎么"]);
    assert!(is_question("今天唱歌?", &q));
    assert!(is_question("今天唱歌？", &q));
    assert!(is_question("今天唱歌吗", &q));
    assert!(is_question("这个怎么玩😀", &q));
    assert!(!is_question("今天唱歌。", &q));
}

#[test]
fn clip_counts_characters_not_bytes() {
    assert_eq!(clip("一二三四五", 3), "一二三");
    assert_eq!(clip("ab😀cd", 3), "ab😀");
    assert_eq!(clip("短", 10), "短");
}
