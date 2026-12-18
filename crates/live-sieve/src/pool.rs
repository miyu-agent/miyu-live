//! 候选池：没有令牌的弹幕在这里等。令牌回来时挑分数最高的出（分数一样挑新的）；满了挤掉分数最低的（分数一样挤最早的，
//! 可能是刚来的这一条自己）；每条最多等一段时间。

use crate::{Category, Line, Scores};

/// 算分数要看的事实。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Facts {
    /// 带问号或者疑问词。
    pub question: bool,
    /// 戴着这个直播间的粉丝牌时的等级。
    pub badge_level: Option<u32>,
    /// 是会员。
    pub member: bool,
    /// 归一以后的字数。
    pub chars: usize,
    /// 叫了 AI 的名字。
    pub named: bool,
}

/// 候选池里的分数：每一项的分值都在 [`Scores`] 里。
#[must_use]
pub fn score(scores: &Scores, facts: &Facts) -> i64 {
    let mut total = 0i64;
    if facts.question {
        total += scores.question;
    }
    if let Some(level) = facts.badge_level {
        total += scores.badge_level * i64::from(level.min(scores.badge_level_max));
    }
    if facts.member {
        total += scores.member;
    }
    if facts.chars <= scores.short_chars {
        total += scores.short;
    }
    if facts.named {
        total += scores.named;
    }
    total
}

/// 池里的一条。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub(crate) line: Line,
    pub(crate) score: i64,
    /// 进来的先后（越大越新）。
    pub(crate) seq: u64,
}

impl Candidate {
    fn named(&self) -> bool {
        self.line.category == Category::Named
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Pool {
    items: Vec<Candidate>,
}

impl Pool {
    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub(crate) fn has_named(&self) -> bool {
        self.items.iter().any(Candidate::named)
    }

    /// 放进去，池最多 `size` 条。交回被挤掉的那一条（可能是它自己）。
    pub(crate) fn push(&mut self, item: Candidate, size: usize) -> Option<Candidate> {
        if size == 0 {
            return Some(item);
        }
        if self.items.len() < size {
            self.items.push(item);
            return None;
        }
        let lowest = self
            .items
            .iter()
            .enumerate()
            .min_by_key(|(_, c)| (c.score, c.seq))
            .map(|(index, c)| (index, c.score));
        match lowest {
            // 新来的比池里最低的还低：挤掉它自己。分数一样时池里那一条更早，挤池里的。
            Some((_, low)) if item.score < low => Some(item),
            Some((index, _)) => {
                let out = self.items.swap_remove(index);
                self.items.push(item);
                Some(out)
            }
            None => {
                self.items.push(item);
                None
            }
        }
    }

    /// 拿出分数最高的（分数一样拿新的）；`named_only` 时只在叫了名字的里面挑。
    pub(crate) fn take_best(&mut self, named_only: bool) -> Option<Candidate> {
        let index = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, c)| !named_only || c.named())
            .max_by_key(|(_, c)| (c.score, c.seq))
            .map(|(index, _)| index)?;
        Some(self.items.swap_remove(index))
    }

    /// 拿出到 `now` 已经等满 `wait` 的，按进来的先后。
    pub(crate) fn expire(&mut self, now: u64, wait: u64) -> Vec<Candidate> {
        let (mut gone, kept): (Vec<Candidate>, Vec<Candidate>) = std::mem::take(&mut self.items)
            .into_iter()
            .partition(|c| c.line.at.saturating_add(wait) <= now);
        self.items = kept;
        gone.sort_by_key(|c| c.seq);
        gone
    }

    /// 最早一条等满的时刻。
    pub(crate) fn next_expiry(&self, wait: u64) -> Option<u64> {
        self.items
            .iter()
            .map(|c| c.line.at.saturating_add(wait))
            .min()
    }
}

#[cfg(test)]
mod tests;
