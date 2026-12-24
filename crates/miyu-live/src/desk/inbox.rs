//! 记行的那一头和别的线程之间排着的（[`Inbox`]）：弹幕的那一头放进来要记的行，问判官的线程放进来判完的结论，引擎推来的
//! 事件和推来的新规矩也放进来，都在记行的那一个线程上取出来做。

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::Value;

use crate::bench::Verdict;
use crate::lines::{Entry, Kind};
use crate::reply::Rules;

/// 排着的行最多几条。
pub const INBOX_MAX: usize = 256;
/// 排着的事（引擎的事件、新规矩）最多几批，满了丢最旧的。
pub const SIGNALS_MAX: usize = 256;

/// 交给记行的那一头、要在它的线程上做的事。
#[derive(Debug, Clone, PartialEq)]
pub enum Signal {
    /// 引擎推来的一批事件（`stage.event` 的 `events`）：记进 AI 最近说了的几轮。
    Engine(Vec<Value>),
    /// 配置推来新的接弹幕的规矩：对之后记进会话的弹幕生效。
    Rules(Rules),
    /// 这个会话没有了（`session.configure` 回了 `session_not_found`，施工 LV-48 丁）：还是它的话重开。
    Gone(String),
    /// 平台说了在不在播（施工 LV-64）：叫醒记行的那一头，照共用的 [`crate::air::Air`] 看要不要交、关场景。
    Air,
}

#[derive(Default)]
struct Queue {
    entries: VecDeque<Entry>,
    signals: VecDeque<Signal>,
    /// 判官的结论不丢：一条不交回来，排在它后面的就一直交不出去。条数不会超过问出去的。
    verdicts: VecDeque<Verdict>,
    closed: bool,
    dropped: u64,
}

/// [`Inbox::next`] 拿到的。
#[derive(Debug)]
pub enum Next {
    /// 一条要记的。
    Entry(Entry),
    /// 判官判完的一条。
    Verdict(Verdict),
    /// 一件要在这个线程上做的事。
    Signal(Signal),
    /// 等满了也没有。
    Idle,
    /// 关了。
    Closed,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 几头之间排着的。
#[derive(Default)]
pub struct Inbox {
    queue: Mutex<Queue>,
    ready: Condvar,
}

impl Inbox {
    /// 排一条，不等。满了丢最旧的不付费的一条；全是付费的丢新来的这条（都记数）。
    pub fn push(&self, entry: Entry) {
        let mut queue = lock(&self.queue);
        if queue.closed {
            return;
        }
        if queue.entries.len() >= INBOX_MAX {
            queue.dropped += 1;
            match queue.entries.iter().position(|old| old.kind != Kind::Paid) {
                Some(index) => {
                    queue.entries.remove(index);
                }
                None if entry.kind != Kind::Paid => return,
                None => {
                    queue.entries.pop_front();
                }
            }
        }
        queue.entries.push_back(entry);
        self.ready.notify_one();
    }

    /// 排一件要在记行的线程上做的事，不等。关了的不收；满了丢最旧的一件。
    pub fn signal(&self, signal: Signal) {
        let mut queue = lock(&self.queue);
        if queue.closed {
            return;
        }
        if queue.signals.len() >= SIGNALS_MAX {
            queue.signals.pop_front();
        }
        queue.signals.push_back(signal);
        self.ready.notify_one();
    }

    /// 排一条判官的结论，不等。关了的不收（直播关了，判完的不再交给引擎）。
    pub fn verdict(&self, verdict: Verdict) {
        let mut queue = lock(&self.queue);
        if queue.closed {
            return;
        }
        queue.verdicts.push_back(verdict);
        self.ready.notify_one();
    }

    /// 取一样，最多等 `wait`：先取要做的事，再取判官的结论，再取要记的；关了是 [`Next::Closed`]。`hold` 是要记的先不取、
    /// 留着排队（等会话压完再交场景，施工 LV-74）；这时来了要记的不接着等，回 [`Next::Idle`]。
    pub fn next(&self, wait: Duration, hold: bool) -> Next {
        let mut queue = lock(&self.queue);
        let mut waited = false;
        loop {
            if queue.closed {
                return Next::Closed;
            }
            if let Some(signal) = queue.signals.pop_front() {
                return Next::Signal(signal);
            }
            if let Some(verdict) = queue.verdicts.pop_front() {
                return Next::Verdict(verdict);
            }
            if !hold && let Some(entry) = queue.entries.pop_front() {
                return Next::Entry(entry);
            }
            if waited {
                return Next::Idle;
            }
            let (next, timeout) = self
                .ready
                .wait_timeout(queue, wait)
                .unwrap_or_else(PoisonError::into_inner);
            queue = next;
            waited = hold || timeout.timed_out();
        }
    }

    /// 关了没有。
    #[must_use]
    pub fn is_closed(&self) -> bool {
        lock(&self.queue).closed
    }

    /// 关上：排着的丢掉，之后来的不收（`off` 以后再来的弹幕不进会话，判完的不再交给引擎）。
    pub fn close(&self) {
        let mut queue = lock(&self.queue);
        queue.closed = true;
        queue.entries.clear();
        queue.signals.clear();
        queue.verdicts.clear();
        self.ready.notify_all();
    }

    /// 排满了丢掉的条数。
    #[must_use]
    pub fn dropped(&self) -> u64 {
        lock(&self.queue).dropped
    }
}

#[cfg(test)]
impl Inbox {
    /// 取一条要记的，没有就等（别的跳过）；关了是 `None`。
    pub fn pop(&self) -> Option<Entry> {
        loop {
            match self.next(Duration::from_secs(10), false) {
                Next::Entry(entry) => return Some(entry),
                Next::Closed => return None,
                Next::Verdict(_) | Next::Signal(_) | Next::Idle => {}
            }
        }
    }

    /// 拿走排着的全部行（不关）。
    pub fn take_all(&self) -> Vec<Entry> {
        lock(&self.queue).entries.drain(..).collect()
    }

    /// 排着几条行。
    pub fn queued(&self) -> usize {
        lock(&self.queue).entries.len()
    }

    /// 拿走排着的第一条行（不等、不关）。
    pub fn pop_front(&self) -> Option<Entry> {
        lock(&self.queue).entries.pop_front()
    }
}
