//! 时钟和等待隔在 [`Clock`] 后面：重连的等待、心跳都经它，测试里不真的睡。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 叫停的开关，几个线程共用。
#[derive(Debug, Clone, Default)]
pub struct StopFlag(Arc<AtomicBool>);

impl StopFlag {
    /// 叫停。
    pub fn stop(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// 叫停了没有。
    #[must_use]
    pub fn is_stopped(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// 时钟。
pub trait Clock: Send + Sync {
    /// 单调的时刻（从某个起点算起）。
    fn now(&self) -> Duration;
    /// 墙上时间，Unix 毫秒。
    fn unix_ms(&self) -> i64;
    /// 等 `d`；中途叫停就提前回来。交回 `false` 表示是叫停打断的。
    fn sleep(&self, d: Duration, stop: &StopFlag) -> bool;
}

/// 真的时钟。
#[derive(Debug)]
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    /// 以现在为起点。
    #[must_use]
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

/// 真睡的时候每一小段看一次开关。
const SLICE: Duration = Duration::from_millis(100);

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.origin.elapsed()
    }

    fn unix_ms(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    }

    fn sleep(&self, d: Duration, stop: &StopFlag) -> bool {
        let end = Instant::now() + d;
        loop {
            if stop.is_stopped() {
                return false;
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return true;
            }
            std::thread::sleep(left.min(SLICE));
        }
    }
}
