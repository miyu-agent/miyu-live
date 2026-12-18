//! 照先后交出去（施工 LV-35 丁）：不付费的观众弹幕记进会话以后要先判接不接，几条同时判，后面的可能先判完；交给引擎的
//! 先后却必须照弹幕记进会话的先后。这里只管这件事，不碰钟、网络、磁盘：进来的是「记了一条」（[`Lineup::note`]）和
//! 「这一条判完了」（[`Lineup::settle`]），出去的是「现在可以交的这几条」，照先后。
//!
//! 前面的还没判完，后面判完了的等着；前面的判下来不接，就从队里拿掉，后面判完了要接的马上跟着交出去。直播关掉时整个
//! 清空（[`Lineup::clear`]），之后再判完的旧序号认不得、什么都不交。

use std::collections::VecDeque;

/// 排着的一条：序号、交给引擎时要用的东西、判下来没有（接是 `Some(true)`）。
#[derive(Debug)]
struct Place<T> {
    seq: u64,
    item: T,
    verdict: Option<bool>,
}

/// 记了还没交出去的几条，照记进会话的先后。
#[derive(Debug)]
pub struct Lineup<T> {
    waiting: VecDeque<Place<T>>,
}

impl<T> Default for Lineup<T> {
    fn default() -> Lineup<T> {
        Lineup {
            waiting: VecDeque::new(),
        }
    }
}

impl<T> Lineup<T> {
    /// 记了一条：序号 `seq`，交给引擎时用 `item`。排在已经记了的后面，等它判完。
    pub fn note(&mut self, seq: u64, item: T) {
        self.waiting.push_back(Place {
            seq,
            item,
            verdict: None,
        });
    }

    /// 序号 `seq` 的这一条判完了，`accept` 说接不接。交回现在可以交的几条，照先后：从最前面起，判完了要接的交出去、
    /// 判下来不接的拿掉，碰到还没判完的就停。认不得的序号（清空以前记的、已经判过的）不改什么，照样交回现在可以交的
    /// （总是空的）。
    pub fn settle(&mut self, seq: u64, accept: bool) -> Vec<T> {
        if let Some(place) = self
            .waiting
            .iter_mut()
            .find(|place| place.seq == seq && place.verdict.is_none())
        {
            place.verdict = Some(accept);
        }
        let mut ready = Vec::new();
        while let Some(verdict) = self.waiting.front().and_then(|place| place.verdict) {
            if let Some(place) = self.waiting.pop_front()
                && verdict
            {
                ready.push(place.item);
            }
        }
        ready
    }

    /// 清空：记了还没交出去的都不要了（直播关掉时）。
    pub fn clear(&mut self) {
        self.waiting.clear();
    }

    /// 记了还没交出去的有几条（直播会话被删、重开时数丢了几条）。
    #[must_use]
    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    /// 一条都没有（测试用）。
    #[cfg(test)]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }
}

#[cfg(test)]
mod tests;
