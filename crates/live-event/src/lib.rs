//! 交给上层的事件。不带平台的字段名，别的平台也能用同一套。

/// 发事件的人。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    /// 用户编号；平台不给（匿名连接时常见）就是 0。
    pub id: u64,
    /// 昵称，可能被平台打码。
    pub name: String,
    /// 名字不完整：昵称被打码（带 `*`）或者用户编号是 0。上层据此决定谢不谢名字。
    pub name_incomplete: bool,
}

impl User {
    /// 按规则算出 `name_incomplete`。
    #[must_use]
    pub fn new(id: u64, name: String) -> Self {
        let name_incomplete = id == 0 || name.contains('*');
        Self {
            id,
            name,
            name_incomplete,
        }
    }
}

/// 钱。内部按千分之一元存，免得小数出错；1 金瓜子正好是千分之一元。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Yuan {
    /// 千分之一元的个数。
    pub milli: u64,
}

impl Yuan {
    /// 从整元来。
    #[must_use]
    pub const fn from_yuan(yuan: u64) -> Self {
        Self {
            milli: yuan.saturating_mul(1000),
        }
    }

    /// 从千分之一元来。
    #[must_use]
    pub const fn from_milli(milli: u64) -> Self {
        Self { milli }
    }

    /// 换成元（小数）。
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn as_f64(self) -> f64 {
        self.milli as f64 / 1000.0
    }
}

/// 粉丝牌。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Badge {
    /// 牌名。
    pub name: String,
    /// 等级。
    pub level: u32,
    /// 是不是这个直播间的牌子。
    pub this_room: bool,
}

/// 付费会员的等级，从低到高。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MemberTier {
    /// 舰长。
    Captain,
    /// 提督。
    Admiral,
    /// 总督。
    Governor,
}

/// 一条弹幕。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chat {
    /// 发的人。
    pub user: User,
    /// 文字。表情弹幕是表情的名字。
    pub text: String,
    /// 是不是表情弹幕。
    pub emoticon: bool,
    /// 戴着的粉丝牌。
    pub badge: Option<Badge>,
    /// 会员等级。
    pub member: Option<MemberTier>,
    /// 是不是主播自己。
    pub is_streamer: bool,
    /// 是不是房管。
    pub is_moderator: bool,
    /// 发出的时刻，Unix 毫秒。
    pub time_ms: i64,
}

/// 送礼。同一次连击的几条带同一个 `combo_id`；这一步不合并。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gift {
    /// 送的人。
    pub user: User,
    /// 礼物名。
    pub name: String,
    /// 数量。
    pub count: u32,
    /// 这一条的总价；免费的是 0。
    pub total: Yuan,
    /// 是不是付费礼物。
    pub paid: bool,
    /// 连击的标识，没有就是 `None`。
    pub combo_id: Option<String>,
}

/// 醒目留言。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuperChat {
    /// 发的人。
    pub user: User,
    /// 文字。
    pub text: String,
    /// 价格。
    pub price: Yuan,
    /// 平台给的编号。
    pub id: u64,
}

/// 开通付费会员（上舰）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Membership {
    /// 买的人。
    pub user: User,
    /// 等级。
    pub tier: MemberTier,
    /// 几个月。
    pub months: u32,
    /// 价格。
    pub price: Yuan,
}

/// 「在线人数这一类」的数值是哪一种。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountKind {
    /// 心跳回复里的数（平台已不怎么用，常是 1）。
    Heartbeat,
    /// 高能用户数（在线榜上的人数）。
    OnlineRank,
    /// 看过的人数（累计）。
    Watched,
    /// 点赞数（累计）。
    Likes,
}

/// 连接断开的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Disconnect {
    /// 网络断开、超时、服务器关连接。
    Network(String),
    /// 认证被拒（凭据失效）。
    AuthRejected(String),
    /// 平台的接口交回了错误码（例如被限流）。
    Api {
        /// 平台的错误码，或者 HTTP 状态码。
        code: i64,
        /// 平台的说明。
        message: String,
    },
    /// 报文对不上协议。
    Protocol(String),
}

/// 连接的状态变化。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Connection {
    /// 连上并认证成功。
    Connected {
        /// 真实的房间号。
        room_id: u64,
        /// 这一次连上以前读到的房间信息里，直播间现在在不在播：`Some(true)` 在播，`Some(false)` 没在播，`None` 读不到
        /// （平台没给、给的值认不得）。每次重连都重新读。
        live: Option<bool>,
    },
    /// 断了；`retry_in_ms` 毫秒后重连。
    Disconnected {
        /// 原因。
        reason: Disconnect,
        /// 多久以后重连。
        retry_in_ms: u64,
    },
}

/// 一个事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// 弹幕。
    Chat(Chat),
    /// 送礼。
    Gift(Gift),
    /// 醒目留言。
    SuperChat(SuperChat),
    /// 上舰。
    Membership(Membership),
    /// 进入直播间。
    Enter(User),
    /// 关注主播。
    Follow(User),
    /// 分享直播间。
    Share(User),
    /// 开播。
    LiveStart,
    /// 下播。
    LiveEnd,
    /// 在线人数这一类的数值。
    Count {
        /// 哪一种。
        kind: CountKind,
        /// 数值。
        value: u64,
    },
    /// 连接的状态。
    Connection(Connection),
}

impl Event {
    /// 通道满了也不能丢的事件：花了钱的、开播下播、连接状态。
    #[must_use]
    pub fn must_keep(&self) -> bool {
        match self {
            Self::Gift(g) => g.paid,
            Self::SuperChat(_)
            | Self::Membership(_)
            | Self::LiveStart
            | Self::LiveEnd
            | Self::Connection(_) => true,
            Self::Chat(_)
            | Self::Enter(_)
            | Self::Follow(_)
            | Self::Share(_)
            | Self::Count { .. } => false,
        }
    }
}
