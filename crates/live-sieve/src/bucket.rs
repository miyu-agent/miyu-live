//! 令牌桶，全用整数：令牌按千分之一个存，每毫秒回来 `per_minute / 60` 个千分之一，除不尽的余数（以 1/60 个千分之一为
//! 单位）留着下次加上，不攒误差。

use crate::Budget;

/// 一个令牌是多少个千分之一。
const ONE: u64 = 1_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Bucket {
    /// 有多少个千分之一的令牌。
    milli: u64,
    /// 没凑够一个千分之一的余数，单位是 1/60 个千分之一。总小于 60。
    carry: u64,
    /// 上一次算到的时刻。
    last: u64,
    per_minute: u64,
    /// 最多攒多少个千分之一。
    cap: u64,
}

impl Bucket {
    /// 建一个满的桶。
    pub(crate) fn new(budget: Budget) -> Bucket {
        let cap = budget.burst.saturating_mul(ONE);
        Bucket {
            milli: cap,
            carry: 0,
            last: 0,
            per_minute: budget.per_minute,
            cap,
        }
    }

    /// 把令牌补到 `now`。比上一次早的不算。
    fn refill(&mut self, now: u64) {
        if now <= self.last {
            return;
        }
        let elapsed = now - self.last;
        self.last = now;
        if self.milli >= self.cap {
            self.carry = 0;
            return;
        }
        let gained = elapsed
            .saturating_mul(self.per_minute)
            .saturating_add(self.carry);
        self.milli = self.milli.saturating_add(gained / 60);
        self.carry = gained % 60;
        if self.milli >= self.cap {
            self.milli = self.cap;
            self.carry = 0;
        }
    }

    /// 到 `now` 有没有一个整的令牌；有就拿走，交回 `true`。
    pub(crate) fn take(&mut self, now: u64) -> bool {
        self.refill(now);
        if self.milli >= ONE {
            self.milli -= ONE;
            true
        } else {
            false
        }
    }

    /// 改每分钟回来几个（施工 LV-41 乙）：先照旧的数补到 `now`，之后照新的数回。桶里攒着的、没凑够一个千分之一的余数
    /// 都不动，已经拿走的不追回；攒的上限不变。
    pub(crate) fn set_per_minute(&mut self, now: u64, per_minute: u64) {
        self.refill(now);
        self.per_minute = per_minute;
    }

    /// 下一个整的令牌在什么时刻有。现在就有的交回上一次算到的时刻；永远不会有的（每分钟 0 个、攒的上限不到一个）交回
    /// `None`。
    pub(crate) fn next_at(&self) -> Option<u64> {
        if self.milli >= ONE {
            return Some(self.last);
        }
        if self.per_minute == 0 || self.cap < ONE {
            return None;
        }
        // 还差 need 个千分之一，也就是 need * 60 个余数的单位；每毫秒来 per_minute 个单位。
        let need = (ONE - self.milli).saturating_mul(60) - self.carry;
        Some(self.last.saturating_add(need.div_ceil(self.per_minute)))
    }

    /// 现在有多少个千分之一（测试用）。
    #[cfg(test)]
    pub(crate) fn milli(&self) -> u64 {
        self.milli
    }
}

#[cfg(test)]
mod tests;
