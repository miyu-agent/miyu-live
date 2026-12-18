//! 筛子的配置：施工单 LV-8 第二节丙的每一个数，加上施工单没有给、开工时定的几个（文档里写明）。时间都是毫秒。

use live_event::Yuan;

/// 一份令牌桶的预算。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// 每分钟回来几个令牌。
    pub per_minute: u64,
    /// 最多攒几个。
    pub burst: u64,
}

/// 候选池里的分数，每一项的分值。见 [`crate::score`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scores {
    /// 带问号或者疑问词：10。
    pub question: i64,
    /// 戴着这个直播间的粉丝牌，每一级：1。
    pub badge_level: i64,
    /// 粉丝牌最多按几级算：10（LV-8 开工时定的，免得高等级的牌子压过一切）。
    pub badge_level_max: u32,
    /// 会员：5。
    pub member: i64,
    /// 字数很少：-5。
    pub short: i64,
    /// 归一以后几个字以下算很少：2（两个字也算）。
    pub short_chars: usize,
    /// 叫了 AI 的名字：100（「再加一大截」）。
    pub named: i64,
}

impl Default for Scores {
    fn default() -> Scores {
        Scores {
            question: 10,
            badge_level: 1,
            badge_level_max: 10,
            member: 5,
            short: -5,
            short_chars: 2,
            named: 100,
        }
    }
}

/// 筛子的配置。默认值是开工前定的，不为了某个测试去改。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// AI 的几个叫法，文字里包含任何一个（不分大小写）的弹幕是「叫了名字的」。来自配置，默认是空的。
    pub names: Vec<String>,
    /// 禁词，包含任何一个（不分大小写）就算命中。空的词忽略。默认是空的。
    pub banned: Vec<String>,
    /// 疑问词：弹幕里有它就算问题，在候选池里加分。LV-8 开工时定的一组常见的。
    pub question_words: Vec<String>,
    /// 礼物合计到多少才单独出一行：1 元。
    pub thank_from: Yuan,
    /// 同一个人送同一种礼物，多久里再来的并成一份：3 秒（每来一条从这一条重新算；施工 LV-48 乙从 5 秒收紧，没有量过）。
    pub gift_window: u64,
    /// 一份礼物从第一条起最长并多久：8 秒（施工 LV-48 乙从 10 秒收紧，没有量过）。
    pub gift_window_max: u64,
    /// 刷屏合并的窗口：15 秒，从这一句第一次出现起算，不随重复的延长。
    pub echo_window: u64,
    /// 窗口里多少人发了同一句才出摘要：5。
    pub echo_from: u32,
    /// 小礼物摘要最多多久出一条：15 秒，从上一条摘要以后第一份小礼物进来起算（施工 LV-48 甲从 60 秒改的）。
    pub digest_every: u64,
    /// 小礼物摘要最多列几个名字：5。
    pub digest_names: usize,
    /// 普通弹幕的预算：每分钟 20 条，攒不超过 5 条。
    pub plain: Budget,
    /// 叫了名字的预算：每分钟 10 条，攒不超过 3 条。
    pub named: Budget,
    /// 候选池最多几条：8（再大也不超过 [`crate::POOL_MAX`]）。
    pub pool_size: usize,
    /// 候选池里每条最多等多久：10 秒。
    pub pool_wait: u64,
    /// 分数。
    pub scores: Scores,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            names: Vec::new(),
            banned: Vec::new(),
            question_words: [
                "吗",
                "什么",
                "怎么",
                "为什么",
                "为啥",
                "哪",
                "谁",
                "多少",
                "是不是",
                "能不能",
                "有没有",
                "咋",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            thank_from: Yuan::from_yuan(1),
            gift_window: 3_000,
            gift_window_max: 8_000,
            echo_window: 15_000,
            echo_from: 5,
            digest_every: 15_000,
            digest_names: 5,
            plain: Budget {
                per_minute: 20,
                burst: 5,
            },
            named: Budget {
                per_minute: 10,
                burst: 3,
            },
            pool_size: 8,
            pool_wait: 10_000,
            scores: Scores::default(),
        }
    }
}
