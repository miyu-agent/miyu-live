//! 从 B 站直播间读弹幕、礼物、醒目留言、上舰，交出不带平台字样的事件；扫码登录。
//!
//! 线程加阻塞调用，不用异步运行时。HTTP、WebSocket、时钟都隔在接口后面（[`Http`]、[`Connector`]、
//! [`Clock`]），测试里换成假的。
//!
//! ```no_run
//! use std::time::Duration;
//! use live_bili::{Client, Options, Parts};
//!
//! let client = Client::start(Options::new(5050), Parts::real(), None)?;
//! while let Some(event) = client.recv(Duration::from_secs(1)) {
//!     println!("{event:?}");
//! }
//! # Ok::<(), std::io::Error>(())
//! ```

mod api;
mod client;
mod clock;
mod http;
pub mod login;
mod packet;
mod parse;
mod qr;
mod queue;
mod socket;
mod stats;
#[cfg(test)]
mod testing;

// 事件的定义在 `live-event` 里（LV-8 搬过去的）；库里各处照旧用 `crate::event::…`。
use live_event as event;

pub use client::{Client, Options, Parts, Tap};
pub use clock::{Clock, StopFlag, SystemClock};
pub use event::{
    Badge, Chat, Connection, CountKind, Disconnect, Event, Gift, MemberTier, Membership, SuperChat,
    User, Yuan,
};
pub use http::{Http, HttpError, HttpResponse, USER_AGENT, UreqHttp};
pub use login::Credentials;
pub use packet::Limits;
pub use parse::{Context as RoomContext, Parsed, parse_message};
pub use qr::{qr_modules, qr_png};
pub use socket::{Connector, Recv, Socket, SocketError, TungsteniteConnector};
pub use stats::{NameCounts, Stats};
