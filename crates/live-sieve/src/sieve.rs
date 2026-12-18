//! 筛子的状态机。规则照施工单 LV-8 第二节丙的先后，前面的先起作用。

use std::collections::VecDeque;

use live_event::{Chat, Event, Gift, Membership, SuperChat, User};

use crate::bucket::Bucket;
use crate::echo::{Echo, Noted};
use crate::gifts::{Donors, Gifts, Giver, Unit};
use crate::pool::{Candidate, Facts, Pool, score};
use crate::text::{Words, is_question, normalize};
use crate::{
    Category, Config, Dropped, Held, Input, Line, Live, Output, POOL_MAX, Paid, Reason, Stats,
    TRACE_MAX, Via, Who,
};

/// 交一个输入以后，到点的事最多推几轮（每一轮至少拿掉一样东西；防止写错的条件推不停）。
const STEPS_MAX: usize = 100_000;

/// 筛子。
#[derive(Debug, Clone)]
pub struct Sieve {
    config: Config,
    names: Words,
    banned: Words,
    questions: Words,
    /// 调用者交来的最晚的时刻。
    now: u64,
    /// 到点的事处理到了哪个时刻（不往回走）。
    cursor: u64,
    /// 进候选池的先后。
    seq: u64,
    plain: Bucket,
    named: Bucket,
    pool: Pool,
    echo: Echo,
    gifts: Gifts,
    donors: Donors,
    stats: Stats,
    /// 被丢的弹幕的记录；不记是 `None`。
    trace: Option<VecDeque<Dropped>>,
}

impl Sieve {
    /// 照 `config` 建。
    #[must_use]
    pub fn new(config: Config) -> Sieve {
        Sieve {
            names: Words::new(&config.names),
            banned: Words::new(&config.banned),
            questions: Words::new(&config.question_words),
            now: 0,
            cursor: 0,
            seq: 0,
            plain: Bucket::new(config.plain),
            named: Bucket::new(config.named),
            pool: Pool::default(),
            echo: Echo::default(),
            gifts: Gifts::default(),
            donors: Donors::default(),
            stats: Stats::default(),
            trace: None,
            config,
        }
    }

    /// 配置。
    #[must_use]
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// 打开或者关上被丢的弹幕的记录（回放工具看用；最多留 [`TRACE_MAX`] 条）。
    pub fn trace(&mut self, on: bool) {
        self.trace = on.then(VecDeque::new);
    }

    /// 拿走记录下来的被丢的弹幕。
    pub fn take_dropped(&mut self) -> Vec<Dropped> {
        self.trace
            .as_mut()
            .map(|t| t.drain(..).collect())
            .unwrap_or_default()
    }

    /// 交一个输入，拿回要交出去的东西。`now` 是现在的毫秒数，起点由调用者定；比上一次还早的按上一次算（记数）。
    /// 到了时候还没处理的事（调用者晚叫了）先按各自的时刻处理，再处理这个输入。
    pub fn handle(&mut self, now: u64, input: Input) -> Vec<Output> {
        let mut out = Vec::new();
        if now < self.now {
            self.stats.clock_back += 1;
        } else {
            self.now = now;
        }
        let now = self.now;
        self.advance(now, &mut out);
        if let Input::Event(event) = input {
            self.event(now, event, &mut out);
            self.advance(now, &mut out);
        }
        out
    }

    /// 运行当中改普通弹幕的预算：每分钟回来几个令牌（施工 LV-41 乙）。只改这一个数：`now` 以前到点的事照旧的数先处理完
    /// （交回它们交出去的东西，同 [`Sieve::handle`]），桶里攒着的令牌、候选池、合并窗口都不动，已经放过的不追回；之后
    /// 照新的数回令牌。`now` 比上一次还早的按上一次算（记数）。攒的上限（`burst`）不变。
    pub fn set_plain_budget(&mut self, now: u64, per_minute: u64) -> Vec<Output> {
        let mut out = Vec::new();
        if now < self.now {
            self.stats.clock_back += 1;
        } else {
            self.now = now;
        }
        let now = self.now;
        self.advance(now, &mut out);
        self.plain.set_per_minute(now, per_minute);
        self.config.plain.per_minute = per_minute;
        self.advance(now, &mut out);
        out
    }

    /// 下一次需要被叫醒的毫秒数；没有要等的是 `None`。`handle` 把到它的时刻为止到点的事都处理完了，所以这个时刻
    /// 总是晚于最近一次 `handle` 的时刻。
    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        self.due()
    }

    /// 记数。
    #[must_use]
    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// 留着的东西各有多少。
    #[must_use]
    pub fn held(&self) -> Held {
        Held {
            gifts: self.gifts.len(),
            echoes: self.echo.len(),
            echo_ids: self.echo.ids(),
            pool: self.pool.len(),
            donors: self.donors.people(),
            donor_names: self.donors.names(),
            dropped: self.trace.as_ref().map_or(0, VecDeque::len),
        }
    }

    /// 最早到点的事的时刻（可能已经过了）。
    fn due(&self) -> Option<u64> {
        let c = &self.config;
        let tokens = if self.pool.is_empty() {
            None
        } else if self.pool.has_named() {
            [self.plain.next_at(), self.named.next_at()]
                .into_iter()
                .flatten()
                .min()
        } else {
            self.plain.next_at()
        };
        [
            self.gifts.next_end(c.gift_window, c.gift_window_max),
            self.echo.next_end(c.echo_window),
            self.pool.next_expiry(c.pool_wait),
            self.donors.due(c.digest_every),
            tokens,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// 把到 `now` 为止到点的事按时刻的先后处理完。
    fn advance(&mut self, now: u64, out: &mut Vec<Output>) {
        for _ in 0..STEPS_MAX {
            let Some(at) = self.due() else { break };
            if at > now {
                break;
            }
            let at = at.max(self.cursor);
            self.cursor = at;
            self.fire(at, out);
        }
        self.cursor = now;
    }

    /// 处理在 `at` 到点的事：礼物合并结束、刷屏窗口结束、令牌回来放池里的、池里等满的、小礼物摘要。
    fn fire(&mut self, at: u64, out: &mut Vec<Output>) {
        let (window, max) = (self.config.gift_window, self.config.gift_window_max);
        for unit in self.gifts.close(at, window, max) {
            self.gift_done(at, unit, out);
        }
        let (window, from) = (self.config.echo_window, self.config.echo_from);
        for digest in self.echo.expire(at, window, from) {
            self.stats.out_echo += 1;
            out.push(Output::Digest(digest));
        }
        self.release(at, out);
        for gone in self.pool.expire(at, self.config.pool_wait) {
            self.dropped(Reason::PoolExpired, at, gone.line.text);
        }
        if self
            .donors
            .due(self.config.digest_every)
            .is_some_and(|due| due <= at)
            && let Some(digest) = self.donors.take(self.config.digest_names)
        {
            self.stats.out_small_gifts += 1;
            out.push(Output::Digest(digest));
        }
    }

    /// 令牌回来了就从池里放：叫了名字的令牌只放叫了名字的；普通的令牌放分数最高的。
    fn release(&mut self, at: u64, out: &mut Vec<Output>) {
        loop {
            let (item, via) = if self.pool.has_named() && self.named.take(at) {
                (self.pool.take_best(true), Via::Named)
            } else if !self.pool.is_empty() && self.plain.take(at) {
                (self.pool.take_best(false), Via::Plain)
            } else {
                break;
            };
            let Some(mut item) = item else { break };
            item.line.via = via;
            self.line(item.line, out);
        }
    }

    fn event(&mut self, now: u64, event: Event, out: &mut Vec<Output>) {
        match event {
            Event::Chat(chat) => self.chat(now, chat, out),
            Event::Gift(gift) => self.gift(now, &gift, out),
            Event::SuperChat(sc) => self.super_chat(now, sc, out),
            Event::Membership(m) => self.membership(now, &m, out),
            // 规则 1：只记数。
            Event::Enter(_) => self.stats.enters += 1,
            Event::Follow(_) => self.stats.follows += 1,
            Event::Share(_) => self.stats.shares += 1,
            Event::Count { .. } => self.stats.counts += 1,
            Event::Connection(_) => self.stats.connections += 1,
            // 规则 1：开播、下播原样带出去。
            Event::LiveStart => self.live(Live::Start, out),
            Event::LiveEnd => self.live(Live::End, out),
        }
    }

    fn live(&mut self, live: Live, out: &mut Vec<Output>) {
        self.stats.out_live += 1;
        out.push(Output::Live(live));
    }

    fn chat(&mut self, now: u64, chat: Chat, out: &mut Vec<Output>) {
        self.stats.chats += 1;
        let lowered = chat.text.to_lowercase();
        let named = self.names.hit(&lowered);
        let category = if named {
            Category::Named
        } else {
            Category::Plain
        };
        // 规则 2：主播、房管直接出，不占预算、不合并、不查禁词。
        if chat.is_streamer || chat.is_moderator {
            let who = who(&chat.user, &chat);
            self.line(line(who, chat.text, category, Via::Free, now), out);
            return;
        }
        // 规则 3：禁词。
        if self.banned.hit(&lowered) {
            self.dropped(Reason::Banned, now, chat.text);
            return;
        }
        // 规则 4：表情、空的。只有标点、符号（去掉空白以后一个字母、数字、文字都没有，例如「？」「。。。」）的也算空的
        // （施工 LV-44 丙）：不占预算、不进刷屏合并，所以也不会有一句「N 个人发了 ？」的摘要。
        if chat.emoticon {
            self.dropped(Reason::Emoticon, now, chat.text);
            return;
        }
        if !chat.text.chars().any(char::is_alphanumeric) {
            self.dropped(Reason::Empty, now, chat.text);
            return;
        }
        // 规则 6：刷屏合并。
        let key = normalize(&chat.text);
        match self.echo.note(now, &key, &chat.text, chat.user.id) {
            Noted::Repeat => {
                self.dropped(Reason::Echo, now, chat.text);
                return;
            }
            Noted::First { evicted } => self.stats.echo_evicted += u64::from(evicted),
        }
        // 规则 9、10：预算。
        let user = self.unbanned(&chat.user);
        let facts = Facts {
            question: is_question(&lowered, &self.questions),
            badge_level: chat.badge.as_ref().filter(|b| b.this_room).map(|b| b.level),
            member: chat.member.is_some(),
            chars: key.chars().count(),
            named,
        };
        let who = who(&user, &chat);
        let mut line = line(who, chat.text, category, Via::Free, now);
        if named && self.named.take(now) {
            line.via = Via::Named;
            self.line(line, out);
            return;
        }
        if !named && self.plain.take(now) {
            line.via = Via::Plain;
            self.line(line, out);
            return;
        }
        self.seq += 1;
        let item = Candidate {
            line,
            score: score(&self.config.scores, &facts),
            seq: self.seq,
        };
        let size = self.config.pool_size.min(POOL_MAX);
        if let Some(gone) = self.pool.push(item, size) {
            self.dropped(Reason::PoolFull, now, gone.line.text);
        }
    }

    /// 规则 5：礼物先并起来，结束时再看到没到门槛。
    fn gift(&mut self, now: u64, gift: &Gift, out: &mut Vec<Output>) {
        self.stats.gifts += 1;
        let giver = Giver::of(gift.user.id, &gift.user.name);
        let who = plain_who(&self.unbanned(&gift.user));
        if let Some(unit) = self.gifts.add(now, giver, who, gift) {
            self.stats.gift_flushed += 1;
            self.gift_done(now, unit, out);
        }
    }

    /// 一份礼物合并完：到了门槛的出 `Paid`，其余进小礼物摘要（规则 7）。
    fn gift_done(&mut self, at: u64, unit: Unit, out: &mut Vec<Output>) {
        if unit.paid && unit.total >= self.config.thank_from {
            let what = Paid::Gift {
                name: unit.gift,
                count: unit.count,
            };
            let category = Category::Paid {
                amount: unit.total,
                what,
            };
            self.line(
                line(unit.who, String::new(), category, Via::Free, unit.first),
                out,
            );
        } else {
            self.stats.small_gifts += 1;
            self.donors.add(at, &unit, self.config.digest_names);
        }
    }

    /// 规则 8：醒目留言直接出；文字命中禁词时换成空的、带标记。
    fn super_chat(&mut self, now: u64, sc: SuperChat, out: &mut Vec<Output>) {
        self.stats.super_chats += 1;
        let who = plain_who(&self.unbanned(&sc.user));
        let removed = self.banned.hit(&sc.text.to_lowercase());
        self.stats.banned_super_chat_text += u64::from(removed);
        let category = Category::Paid {
            amount: sc.price,
            what: Paid::SuperChat,
        };
        let text = if removed { String::new() } else { sc.text };
        let mut line = line(who, text, category, Via::Free, now);
        line.text_removed = removed;
        self.line(line, out);
    }

    /// 规则 8：上舰直接出。
    fn membership(&mut self, now: u64, m: &Membership, out: &mut Vec<Output>) {
        self.stats.memberships += 1;
        let who = plain_who(&self.unbanned(&m.user));
        let category = Category::Paid {
            amount: m.price,
            what: Paid::Membership {
                tier: m.tier,
                months: m.months,
            },
        };
        self.line(line(who, String::new(), category, Via::Free, now), out);
    }

    /// 规则 3：昵称命中禁词时昵称换成空的、名字算不完整。
    fn unbanned(&mut self, user: &User) -> User {
        if self.banned.hit(&user.name.to_lowercase()) {
            self.stats.banned_names += 1;
            User {
                id: user.id,
                name: String::new(),
                name_incomplete: true,
            }
        } else {
            user.clone()
        }
    }

    fn line(&mut self, line: Line, out: &mut Vec<Output>) {
        match line.category {
            Category::Paid { .. } => self.stats.out_paid += 1,
            Category::Named => self.stats.out_named += 1,
            Category::Plain => self.stats.out_plain += 1,
        }
        out.push(Output::Line(line));
    }

    fn dropped(&mut self, reason: Reason, at: u64, text: String) {
        let counter = match reason {
            Reason::Banned => &mut self.stats.banned,
            Reason::Emoticon => &mut self.stats.emoticon,
            Reason::Empty => &mut self.stats.empty,
            Reason::Echo => &mut self.stats.echo,
            Reason::PoolFull => &mut self.stats.pool_full,
            Reason::PoolExpired => &mut self.stats.pool_expired,
        };
        *counter += 1;
        if let Some(trace) = self.trace.as_mut() {
            while trace.len() >= TRACE_MAX {
                trace.pop_front();
            }
            trace.push_back(Dropped { reason, at, text });
        }
    }
}

/// 弹幕的人：带主播、房管、会员、粉丝牌。
fn who(user: &User, chat: &Chat) -> Who {
    Who {
        id: user.id,
        name: user.name.clone(),
        name_incomplete: user.name_incomplete,
        streamer: chat.is_streamer,
        moderator: chat.is_moderator,
        member: chat.member,
        badge: chat.badge.clone(),
    }
}

/// 礼物、醒目留言、上舰的人：事件里只有编号和昵称。
fn plain_who(user: &User) -> Who {
    Who {
        id: user.id,
        name: user.name.clone(),
        name_incomplete: user.name_incomplete,
        streamer: false,
        moderator: false,
        member: None,
        badge: None,
    }
}

fn line(who: Who, text: String, category: Category, via: Via, at: u64) -> Line {
    Line {
        who,
        text,
        text_removed: false,
        category,
        via,
        at,
    }
}
