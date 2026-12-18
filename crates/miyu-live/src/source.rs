//! 直播间的事件从哪来：隔在 [`Source`]、[`Opener`] 后面。真的是 `live-bili` 的连接（[`BiliOpener`]）；设了
//! `MIYU_LIVE_TEST_FEED` 的是照录音文件回放（[`crate::feed`]），不发任何网络请求；测试里换成假的。

use std::time::Duration;

use live_bili::{Client, Credentials, Options, Parts};
use live_event::Event;

/// 一个连着的直播间。丢掉它就停。
pub trait Source: Send {
    /// 取一个事件，最多等 `timeout`；没有的是 `None`。
    fn recv(&mut self, timeout: Duration) -> Option<Event>;
    /// 不会再有事件了（连接的线程结束了、回放完了）。
    fn finished(&self) -> bool;
}

/// 连一个直播间。
pub trait Opener: Send + Sync {
    /// 连直播间 `room`，带上凭据（`None` 是匿名）。
    ///
    /// # Errors
    ///
    /// 起不来：为什么（不带凭据的值）。
    fn open(&self, room: u64, credentials: Option<Credentials>) -> Result<Box<dyn Source>, String>;
}

/// 真的：`live-bili` 的连接线程。
pub struct BiliOpener;

struct BiliSource(Client);

impl Source for BiliSource {
    fn recv(&mut self, timeout: Duration) -> Option<Event> {
        self.0.recv(timeout)
    }

    fn finished(&self) -> bool {
        self.0.is_finished()
    }
}

impl Opener for BiliOpener {
    fn open(&self, room: u64, credentials: Option<Credentials>) -> Result<Box<dyn Source>, String> {
        let mut options = Options::new(room);
        options.credentials = credentials;
        let client =
            Client::start(options, Parts::real(), None).map_err(|error| error.to_string())?;
        Ok(Box::new(BiliSource(client)))
    }
}
