//! 有上限的事件通道。满了丢最旧的普通事件；付费事件、开播下播、连接状态不丢。

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

use crate::event::Event;

/// 不能丢的事件最多攒多少条。正常用法到不了：只有上层一直不取才会满，满了以后新来的也记成丢掉。
const KEEP_CEILING_FACTOR: usize = 4;

#[derive(Default)]
struct Inner {
    items: VecDeque<Event>,
    dropped: u64,
    dropped_kept: u64,
    closed: bool,
}

/// 事件通道。生产的一头在连接线程里，取的一头在上层。
pub(crate) struct EventQueue {
    cap: usize,
    inner: Mutex<Inner>,
    ready: Condvar,
}

impl EventQueue {
    pub(crate) fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            inner: Mutex::new(Inner::default()),
            ready: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// 放一条。满了的时候：丢最旧的一条普通事件；没有普通事件可丢时，新来的是普通事件就丢新来的，
    /// 是不能丢的事件就照放（最多放到上限的几倍）。
    pub(crate) fn push(&self, event: Event) {
        let mut g = self.lock();
        if g.items.len() >= self.cap {
            if let Some(i) = g.items.iter().position(|e| !e.must_keep()) {
                g.items.remove(i);
                g.dropped += 1;
            } else if !event.must_keep() {
                g.dropped += 1;
                return;
            } else if g.items.len() >= self.cap.saturating_mul(KEEP_CEILING_FACTOR) {
                g.dropped_kept += 1;
                return;
            }
        }
        g.items.push_back(event);
        drop(g);
        self.ready.notify_one();
    }

    /// 取一条，最多等 `timeout`。通道关了并且空了交回 `None`。
    pub(crate) fn pop(&self, timeout: Duration) -> Option<Event> {
        let g = self.lock();
        let (mut g, _) = self
            .ready
            .wait_timeout_while(g, timeout, |i| i.items.is_empty() && !i.closed)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        g.items.pop_front()
    }

    /// 连接线程结束时关上，取的一头不再等。
    pub(crate) fn close(&self) {
        self.lock().closed = true;
        self.ready.notify_all();
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.lock().closed
    }

    /// （丢掉的普通事件，丢掉的不能丢的事件）。
    pub(crate) fn dropped(&self) -> (u64, u64) {
        let g = self.lock();
        (g.dropped, g.dropped_kept)
    }
}

#[cfg(test)]
mod tests;
