//! 筛子的输入、输出和记数。

use live_event::{Badge, Event, MemberTier, Yuan};

/// 交给筛子的东西。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// 平台交来的一个事件。
    Event(Event),
    /// 到了 [`crate::Sieve::deadline`] 说的时刻。
    Tick,
}

/// 说这句话、花这笔钱的人。照事件抄过来；昵称命中禁词时昵称换成空的、算名字不完整。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Who {
    /// 用户编号；平台不给就是 0。
    pub id: u64,
    /// 昵称。
    pub name: String,
    /// 名字不完整：被打码、编号是 0，或者昵称命中禁词被拿掉了。
    pub name_incomplete: bool,
    /// 是不是主播自己。
    pub streamer: bool,
    /// 是不是房管。
    pub moderator: bool,
    /// 会员等级（只有弹幕带）。
    pub member: Option<MemberTier>,
    /// 戴着的粉丝牌（只有弹幕带）。
    pub badge: Option<Badge>,
}

/// 花的钱买的是什么。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Paid {
    /// 礼物；同一个人 5 秒里连着送的同一种礼物并成了一份。
    Gift {
        /// 礼物名。
        name: String,
        /// 合计的数量。
        count: u32,
    },
    /// 醒目留言。
    SuperChat,
    /// 开通会员。
    Membership {
        /// 等级。
        tier: MemberTier,
        /// 几个月。
        months: u32,
    },
}

/// 一行的类别。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Category {
    /// 花了钱的。
    Paid {
        /// 金额（合并的礼物是合计）。
        amount: Yuan,
        /// 是什么。
        what: Paid,
    },
    /// 文字里叫了 AI 的名字。
    Named,
    /// 普通的。
    Plain,
}

/// 这一行占了哪一份预算。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    /// 不占预算：主播、房管、付费的。
    Free,
    /// 占普通弹幕的预算。叫了名字的弹幕在自己的预算用完以后，也可以从候选池里占这一份出去。
    Plain,
    /// 占叫了名字的预算。
    Named,
}

/// 一行要记进会话的话。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// 谁。
    pub who: Who,
    /// 文字。礼物、上舰是空的。
    pub text: String,
    /// 文字命中禁词被拿掉了（只有醒目留言会这样：钱是真的，照样出）。
    pub text_removed: bool,
    /// 类别。
    pub category: Category,
    /// 占了哪一份预算。
    pub via: Via,
    /// 进筛子的时刻（毫秒，和 `handle` 的 `now` 同一个钟）。合并的礼物是第一份进来的时刻。
    pub at: u64,
}

/// 一行摘要：一件事实和它的数字。只是数据，怎么写成给模型看的话由上层定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Digest {
    /// 刷屏：15 秒里很多人发了同一句。
    Echo {
        /// 这一句（窗口里第一条的原文）。
        text: String,
        /// 多少人发了（编号是 0 的照条数算）。
        people: u32,
        /// 一共多少条。
        messages: u32,
    },
    /// 这段时间送了小礼物（不到致谢门槛的、免费的）的人。
    SmallGifts {
        /// 最多几个名字，名字完整的排前面。
        names: Vec<String>,
        /// 一共多少人。
        people: u32,
        /// 一共多少个礼物（数量的合计）。
        count: u32,
        /// 付费的小礼物的金额合计。
        total: Yuan,
    },
}

/// 开播、下播。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Live {
    /// 开播。
    Start,
    /// 下播。
    End,
}

/// 筛子交出去的东西。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    /// 一行话。
    Line(Line),
    /// 一行摘要。
    Digest(Digest),
    /// 开播、下播，原样带出去。
    Live(Live),
}

/// 弹幕被丢掉的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// 命中禁词。
    Banned,
    /// 表情弹幕。
    Emoticon,
    /// 空的：没有字，或者只有标点、符号（施工 LV-44 丙）。
    Empty,
    /// 刷屏合并掉的。
    Echo,
    /// 候选池满了被挤掉。
    PoolFull,
    /// 在候选池里等过了时限。
    PoolExpired,
}

/// 一条被丢掉的弹幕（只在打开记录时留，见 [`crate::Sieve::trace`]）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dropped {
    /// 原因。
    pub reason: Reason,
    /// 丢的时刻。
    pub at: u64,
    /// 文字。
    pub text: String,
}

/// 记数。只增不减。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(clippy::struct_field_names)]
pub struct Stats {
    /// 进来的弹幕（含表情、空的、主播的）。
    pub chats: u64,
    /// 进来的礼物（每一条）。
    pub gifts: u64,
    /// 进来的醒目留言。
    pub super_chats: u64,
    /// 进来的上舰。
    pub memberships: u64,
    /// 只记数的：进场。
    pub enters: u64,
    /// 只记数的：关注。
    pub follows: u64,
    /// 只记数的：分享。
    pub shares: u64,
    /// 只记数的：人数这一类的数值。
    pub counts: u64,
    /// 只记数的：连接状态。
    pub connections: u64,
    /// 丢掉的弹幕：禁词。
    pub banned: u64,
    /// 丢掉的弹幕：表情。
    pub emoticon: u64,
    /// 丢掉的弹幕：空的。
    pub empty: u64,
    /// 丢掉的弹幕：刷屏合并。
    pub echo: u64,
    /// 丢掉的弹幕：候选池满了被挤掉。
    pub pool_full: u64,
    /// 丢掉的弹幕：在候选池里等过了时限。
    pub pool_expired: u64,
    /// 昵称命中禁词、被拿掉的次数。
    pub banned_names: u64,
    /// 醒目留言的文字命中禁词、被拿掉的次数。
    pub banned_super_chat_text: u64,
    /// 刷屏的表满了，丢掉最旧的句子的次数。
    pub echo_evicted: u64,
    /// 礼物合并的表满了，提前结束最早一份的次数。
    pub gift_flushed: u64,
    /// 合并完进了小礼物摘要的礼物份数。
    pub small_gifts: u64,
    /// 出去的：付费的行。
    pub out_paid: u64,
    /// 出去的：叫了名字的行。
    pub out_named: u64,
    /// 出去的：普通的行。
    pub out_plain: u64,
    /// 出去的：刷屏摘要。
    pub out_echo: u64,
    /// 出去的：小礼物摘要。
    pub out_small_gifts: u64,
    /// 出去的：开播、下播。
    pub out_live: u64,
    /// 调用者交来的时刻比上一次还早的次数（按上一次算）。
    pub clock_back: u64,
}

/// 筛子里留着的东西各有多少（量上限用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Held {
    /// 合并中的礼物份数。
    pub gifts: usize,
    /// 刷屏表里记着的句子。
    pub echoes: usize,
    /// 刷屏表里记着的用户编号（所有句子加起来）。
    pub echo_ids: usize,
    /// 候选池里的弹幕。
    pub pool: usize,
    /// 小礼物摘要里记着的人。
    pub donors: usize,
    /// 小礼物摘要里记着的名字。
    pub donor_names: usize,
    /// 记录下来的被丢的弹幕。
    pub dropped: usize,
}
