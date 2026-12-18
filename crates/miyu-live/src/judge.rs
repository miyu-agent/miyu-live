//! 判官（施工 LV-31，设计 LV-29 第三节、第十节）：一批弹幕判一次要不要因为它们开口。条件、走哪条路、判官的请求、读
//! 回答、算分都调群聊内核 `miyu-chat` 的函数（和 im 用同一个库），这里只把直播的事实拼成它要的样子。
//!
//! 分两半：纯的这一半（装载、[`Referee::weigh`]、[`Referee::messages`]、[`Referee::read`]、[`Referee::settle`]）不碰钟、
//! 网络、磁盘，不起核心就能测；调核心的那一半在 `call.rs`（[`Referee::judge`]：`venue.records`、`persona.read`、
//! `model.call`）。
//!
//! 给判官看的十六份原文在 `package/live/data/judge/`，出厂参数在 `package/live/data/defaults.toml`，都编进程序；造不出来
//! 是程序的错（[`Referee::load`] 交回 [`LoadError`]），不悄悄退回。
//!
//! 记行的那一头一条弹幕判一次（施工 LV-35 丁，`crate::desk`）：入口是 [`Referee::weigh`] 和 [`Referee::judge`]，后者在
//! 问判官的线程上调（`crate::bench`）。

mod call;

use std::sync::atomic::AtomicBool;

use miyu_chat::{
    Ask, Conditions, Facts, File, JudgeMessage, JudgeSources, JudgeTexts, Judgement, Kind, Mode,
    Params, Problem, Reply, Route, Said, Score, Source, Standing, Unreadable, conditions, read,
    request, route, score,
};
use miyu_kernel::id::{ExternalId, Seq, VenueId};
use miyu_kernel::template::TemplateError;
use miyu_kernel::time::{Timestamp, UtcOffset};

pub use call::Call;
#[cfg(test)]
pub use call::{PURPOSE, SIDE};

/// 包文件夹 `data/judge/` 下的一份原文，编进程序。
macro_rules! judge_text {
    ($name:literal) => {
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../package/live/data/judge/",
            $name
        ))
    };
}

/// 给判官看的十六份原文：文件名和原文，照 `miyu-chat` 的 [`JudgeSources`] 的先后。
pub const TEXTS: [(&str, &str); 16] = [
    ("system.txt", judge_text!("system.txt")),
    ("persona-open.txt", judge_text!("persona-open.txt")),
    ("persona-close.txt", judge_text!("persona-close.txt")),
    ("reply.txt", judge_text!("reply.txt")),
    ("moderation-only.txt", judge_text!("moderation-only.txt")),
    ("violations.txt", judge_text!("violations.txt")),
    ("answer.txt", judge_text!("answer.txt")),
    ("records-open.txt", judge_text!("records-open.txt")),
    ("records-close.txt", judge_text!("records-close.txt")),
    ("current-open.txt", judge_text!("current-open.txt")),
    ("current-close.txt", judge_text!("current-close.txt")),
    ("decoded-open.txt", judge_text!("decoded-open.txt")),
    ("decoded-close.txt", judge_text!("decoded-close.txt")),
    ("answering-open.txt", judge_text!("answering-open.txt")),
    ("answering-line.txt", judge_text!("answering-line.txt")),
    ("answering-close.txt", judge_text!("answering-close.txt")),
];

/// 直播包的出厂参数（`package/live/data/defaults.toml`）：照抄 im 的那一份、改了七项。
pub const DEFAULTS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../package/live/data/defaults.toml"
));

/// 出厂参数文件的名字：`Params::read` 报问题时照它说是哪个文件。
pub const DEFAULTS_NAME: &str = "defaults.toml";

/// 装载不成：编进程序的原文或者出厂参数有错，是打包的错。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    /// 原文的模板写坏了（`violations.txt`、`answering-line.txt`）。
    Texts(TemplateError),
    /// 出厂参数读不成：`Params::read` 交回的全部问题。
    Params(Vec<Problem>),
}

/// 判官：编进程序的原文和出厂参数，加上「这个核心认不认 `model.call` 的 `effort`」。
#[derive(Debug)]
pub struct Referee {
    texts: JudgeTexts,
    params: Params,
    /// 带不带 `effort: "off"`：核心回过 `bad_params`、去掉它以后又问成了，就是假，之后不再带（[`Referee::judge`]）。
    effort: AtomicBool,
}

/// 这一批里的一行：已经记进会话的一条弹幕。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// 它在直播会话里的序号（`session.send` 交回的）。
    pub seq: u64,
    /// 发的人的编号（`live:u<编号>` 这样的写法，同记进会话时的 `as.external`）。
    pub sender: String,
    /// 是不是点名叫 AI（筛子认的：名字出现在弹幕里，不分大小写）。
    pub named: bool,
    /// 点名的这一行是不是只叫了名字、没说别的。
    pub hollow: bool,
}

/// AI 最近的一轮回答：从第一句开始说到最后一句说完，回的是哪几个人。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    /// 开始说的时刻，Unix 毫秒。
    pub began: u64,
    /// 说完的时刻，Unix 毫秒；还没说完的写开始的时刻。
    pub ended: u64,
    /// 回的是谁：发的人的编号（同 [`Row::sender`]）。
    pub to: Vec<String>,
}

/// 要判的一批：场所、这一批的行（照先后）、最近几轮回答、此刻。
#[derive(Debug, Clone, Copy)]
pub struct Batch<'a> {
    /// 场所编号 `live:<房间号>`。
    pub venue: &'a str,
    /// 这一批的行，照先后；至少一行。
    pub rows: &'a [Row],
    /// 最近几轮回答，先后不要紧。
    pub turns: &'a [Turn],
    /// 此刻，Unix 毫秒。
    pub now: u64,
}

/// 一批拼不成 `miyu-chat` 要的事实。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadBatch {
    /// 一行都没有。
    Empty,
    /// 场所编号不合写法。
    Venue,
    /// 第几行（从 0 数）的序号是 0，或者发的人的编号不合写法。
    Row(usize),
    /// 第几轮（从 0 数）回的人的编号不合写法，或者时刻超出了范围。
    Turn(usize),
    /// 此刻超出了范围。
    Now,
}

/// 一批弹幕拼好的事实和 `miyu-chat` 算出来的条件、路。
#[derive(Debug, Clone, PartialEq)]
pub struct Weighed {
    /// 这一批每一行的序号，照先后。
    pub seqs: Vec<u64>,
    /// 交给 `miyu-chat` 的事实。
    pub facts: Facts,
    /// 交给 `miyu-chat` 的最近几轮回答。
    pub replies: Vec<Reply>,
    /// 此刻。
    pub clock: miyu_chat::Clock,
    /// 成立了的条件（`miyu_chat::conditions`）。
    pub conditions: Conditions,
    /// 走哪条路（`miyu_chat::route`）。
    pub route: Route,
}

/// 判不了：判不了的这一批，有点名的照接，别的不接（照 im）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unjudged {
    /// 回答读不出来（`miyu_chat::read` 交回的）。
    Unreadable(Unreadable),
    /// 等不到：一次或者一整次超时了。
    Timeout,
    /// 核心拒了：原因码。
    Refused(String),
    /// 没有问：路不是 `Judge`（`Record` 的不接，`Commit` 的接）。
    NotAsked,
}

/// 判官的回答和算出来的分。
#[derive(Debug, Clone, PartialEq)]
pub struct Judged {
    /// 五维、`should_reply`、`to_bot`、`substance`、理由。
    pub judgement: Judgement,
    /// `raw`、`adjust`、`bonus`、`lift`、`threshold`、`total` 和结论。
    pub score: Score,
}

/// 一次判断的结论。
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    /// 接不接。
    pub speak: bool,
    /// 判成了的回答和分，或者判不了的原因。
    pub judged: Result<Judged, Unjudged>,
    /// 问了判官几次（去掉 `effort` 重问的那一次不算）。
    pub tries: u32,
    /// 回答的模型 `<供应商>/<模型>`；没有回答的是 `None`。
    pub model: Option<String>,
    /// 从开始到有结论的毫秒数。
    pub millis: u64,
}

impl Referee {
    /// 从编进程序的原文和出厂参数造判官。
    ///
    /// # Errors
    ///
    /// 原文的模板写坏了，或者出厂参数读不成（少一项、类型不对、多了不认识的项）。
    pub fn load() -> Result<Referee, LoadError> {
        Referee::build(&TEXTS, DEFAULTS)
    }

    /// 同 [`Referee::load`]，原文和出厂参数由调用的一方交（测试用它试坏的）。
    ///
    /// # Errors
    ///
    /// 同 [`Referee::load`]。
    pub fn build(texts: &[(&str, &str); 16], defaults: &str) -> Result<Referee, LoadError> {
        let text = |index: usize| texts[index].1.to_string();
        let sources = JudgeSources {
            system: text(0),
            persona_open: text(1),
            persona_close: text(2),
            reply: text(3),
            moderation_only: text(4),
            violations: text(5),
            answer: text(6),
            records_open: text(7),
            records_close: text(8),
            current_open: text(9),
            current_close: text(10),
            decoded_open: text(11),
            decoded_close: text(12),
            answering_open: text(13),
            answering_line: text(14),
            answering_close: text(15),
        };
        let texts = JudgeTexts::new(sources).map_err(LoadError::Texts)?;
        let params = Params::read(&defaults_file(defaults)).map_err(LoadError::Params)?;
        Ok(Referee {
            texts,
            params,
            effort: AtomicBool::new(true),
        })
    }

    /// 同一个判官，问判官的时限换成 `attempt`、`total` 毫秒（测试用：不真的等出厂的十几秒）。
    #[cfg(test)]
    #[must_use]
    pub fn with_timeouts(mut self, attempt: i64, total: i64) -> Referee {
        self.params.judge.attempt_timeout = attempt;
        self.params.judge.timeout = total;
        self
    }

    /// 出厂参数（测试用）。
    #[cfg(test)]
    #[must_use]
    pub fn params(&self) -> &Params {
        &self.params
    }

    /// 一批弹幕的事实（纯的）：拼成 `miyu-chat` 的 [`Facts`]、[`Reply`]，调 `conditions`、`route`。
    ///
    /// - 有点名的行：冲 AI 来（`addressed`），发的人取点名的最后一行的；点名的行都只叫了名字的是 `hollow`（加 0 分）。
    ///   没有点名的：发的人取这一批最后一行的。
    /// - 序号取这一批最后一行的，场所编号照交进来的。
    /// - 直播没有的几格（@ 了别人、引用、戳、只有图、没有字）都是假，发的人一律是普通成员，没有「正在回的人」。
    ///
    /// # Errors
    ///
    /// 一行都没有，或者编号、序号、时刻不合写法（[`BadBatch`]）。
    pub fn weigh(&self, batch: &Batch<'_>) -> Result<Weighed, BadBatch> {
        let last = batch.rows.last().ok_or(BadBatch::Empty)?;
        let venue = VenueId::parse(batch.venue).map_err(|_| BadBatch::Venue)?;
        let mut seqs = Vec::with_capacity(batch.rows.len());
        for (index, row) in batch.rows.iter().enumerate() {
            Seq::new(row.seq).ok_or(BadBatch::Row(index))?;
            ExternalId::parse(&row.sender).map_err(|_| BadBatch::Row(index))?;
            seqs.push(row.seq);
        }
        let named: Vec<&Row> = batch.rows.iter().filter(|row| row.named).collect();
        let who = named.last().copied().unwrap_or(last);
        let index = batch.rows.len() - 1;
        let facts = Facts {
            venue,
            msg: Seq::new(last.seq).ok_or(BadBatch::Row(index))?,
            said: Said {
                sender: ExternalId::parse(&who.sender).map_err(|_| BadBatch::Row(index))?,
                standing: Standing::Member,
                addressed: !named.is_empty(),
            },
            mentions_others: false,
            quotes_other: false,
            textless: false,
            media_only: false,
            hollow: !named.is_empty() && named.iter().all(|row| row.hollow),
            poked: false,
        };
        let replies = replies(batch.turns)?;
        let clock = miyu_chat::Clock {
            now: stamp(batch.now).ok_or(BadBatch::Now)?,
            offset: UtcOffset::UTC,
        };
        let conditions = conditions(&facts, &[], (&replies, &[]), clock, &self.params.chatty);
        let route = route(&conditions, &facts.said, &self.params.chatty);
        Ok(Weighed {
            seqs,
            facts,
            replies,
            clock,
            conditions,
            route,
        })
    }

    /// 判官的请求（纯的）：`miyu-chat` 的 `request`，打分（`Mode::Reply`）。`persona` 是人格的说明（不带的是 `None`），
    /// `records` 是这一批第一行之前的记录，`current` 是这一批每一行渲染好的样子，都照核心渲染的原样。
    #[must_use]
    pub fn messages(
        &self,
        persona: Option<String>,
        records: String,
        current: String,
    ) -> Vec<JudgeMessage> {
        let ask = Ask {
            persona,
            records,
            current,
            decoded: None,
            mode: Mode::Reply,
            answering: Vec::new(),
        };
        request(&self.texts, &ask, &self.params.chatty)
    }

    /// 读判官的回答（纯的）：`miyu-chat` 的 `read`，理由照出厂参数截。
    ///
    /// # Errors
    ///
    /// 读不出来（[`Unreadable`]）。
    pub fn read(&self, answer: &str) -> Result<Judgement, Unreadable> {
        read(answer, Mode::Reply, self.params.judge.reason_chars)
    }

    /// 算分、下结论（纯的）：判成了的照 `miyu-chat` 的 `score`；判不了的，主触发是冲 AI 来（这一批有点名）的照接，别的
    /// 不接（照 im）。`tries`、`model`、`millis` 留给调核心的一方填。
    #[must_use]
    pub fn settle(&self, weighed: &Weighed, answer: Result<Judgement, Unjudged>) -> Outcome {
        let judged = answer.map(|judgement| {
            let score = score(
                &judgement,
                &weighed.conditions,
                (&weighed.replies, &weighed.facts.said.sender),
                weighed.clock,
                &self.params.chatty,
            );
            Judged { judgement, score }
        });
        let speak = match &judged {
            Ok(judged) => judged.score.reply,
            Err(Unjudged::NotAsked) => weighed.route == Route::Commit,
            Err(_) => weighed.conditions.primary() == Some(Kind::Direct),
        };
        Outcome {
            speak,
            judged,
            tries: 0,
            model: None,
            millis: 0,
        }
    }
}

/// 出厂参数文件交给 `Params::read` 的样子。
fn defaults_file(text: &str) -> File {
    File {
        source: Source::Factory,
        name: DEFAULTS_NAME.to_string(),
        text: text.to_string(),
    }
}

/// Unix 毫秒换成内核的时刻；超出范围的是 `None`。
fn stamp(millis: u64) -> Option<Timestamp> {
    Timestamp::from_unix_millis(i64::try_from(millis).ok()?)
}

/// 最近几轮回答拼成 `miyu-chat` 的 [`Reply`]：`at` 是开始说的时刻，`last` 是说完的时刻（早于开始的照开始）。
fn replies(turns: &[Turn]) -> Result<Vec<Reply>, BadBatch> {
    turns
        .iter()
        .enumerate()
        .map(|(index, turn)| {
            let at = stamp(turn.began).ok_or(BadBatch::Turn(index))?;
            let last = stamp(turn.ended.max(turn.began)).ok_or(BadBatch::Turn(index))?;
            let to = turn
                .to
                .iter()
                .map(|one| ExternalId::parse(one).map_err(|_| BadBatch::Turn(index)))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Reply { at, last, to })
        })
        .collect()
}

#[cfg(test)]
mod tests;
