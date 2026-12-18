//! 时钟隔在 [`Clock`] 后面：筛子的毫秒数、字幕的清空时刻、二维码还剩多久都经它，测试里换成手拨的。

use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// 时钟。
pub trait Clock: Send + Sync {
    /// 单调的毫秒数（从某个起点算起）。
    fn now_ms(&self) -> u64;
    /// 墙上时间，Unix 毫秒。
    fn unix_ms(&self) -> u64;
}

/// 真的时钟。
#[derive(Debug)]
pub struct SystemClock {
    origin: Instant,
}

impl Default for SystemClock {
    fn default() -> SystemClock {
        SystemClock {
            origin: Instant::now(),
        }
    }
}

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.origin.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn unix_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| {
                u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
            })
    }
}

#[cfg(test)]
/// 手拨的时钟（测试用）：两种时刻一起走，Unix 时刻从 `1_700_000_000_000` 起。
#[derive(Debug, Default, Clone)]
pub struct ManualClock(std::sync::Arc<std::sync::atomic::AtomicU64>);

#[cfg(test)]
impl ManualClock {
    /// 拨到 `ms`。
    pub fn set(&self, ms: u64) {
        self.0.store(ms, std::sync::atomic::Ordering::SeqCst);
    }

    /// 往前拨 `ms`。
    pub fn advance(&self, ms: u64) {
        self.0.fetch_add(ms, std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(test)]
impl Clock for ManualClock {
    fn now_ms(&self) -> u64 {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn unix_ms(&self) -> u64 {
        1_700_000_000_000 + self.now_ms()
    }
}
