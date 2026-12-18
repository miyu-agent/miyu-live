//! 礼物：同一个人送同一种礼物，窗口里再来的并成一份；合计不到门槛的、免费的进小礼物摘要。
//!
//! 「同一个人」看用户编号；编号是 0 的（匿名连接时所有人都是）没法照人分，照「昵称加礼物名」。

use live_event::{Gift, Yuan};

use crate::{DONORS_MAX, Digest, GIFTS_MAX, Who};

/// 认人：编号，或者编号是 0 时的昵称（禁词拿掉以前的原名）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Giver {
    Id(u64),
    Name(String),
}

impl Giver {
    pub(crate) fn of(id: u64, name: &str) -> Giver {
        if id == 0 {
            Giver::Name(name.to_string())
        } else {
            Giver::Id(id)
        }
    }
}

/// 合并中的一份。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unit {
    pub(crate) giver: Giver,
    pub(crate) who: Who,
    pub(crate) gift: String,
    pub(crate) count: u32,
    pub(crate) total: Yuan,
    pub(crate) paid: bool,
    /// 第一条进来的时刻。
    pub(crate) first: u64,
    /// 最近一条进来的时刻。
    pub(crate) last: u64,
}

impl Unit {
    /// 这一份结束的时刻：最近一条再过 `window`，但从第一条算起不超过 `max`。
    pub(crate) fn end(&self, window: u64, max: u64) -> u64 {
        self.last
            .saturating_add(window)
            .min(self.first.saturating_add(max))
    }
}

/// 合并中的礼物，最多 [`GIFTS_MAX`] 份。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Gifts {
    units: Vec<Unit>,
}

impl Gifts {
    pub(crate) fn len(&self) -> usize {
        self.units.len()
    }

    /// 并进一条。表满了、又是新的一份时，交回提前结束的最早一份。
    pub(crate) fn add(&mut self, now: u64, giver: Giver, who: Who, gift: &Gift) -> Option<Unit> {
        if let Some(unit) = self
            .units
            .iter_mut()
            .find(|u| u.giver == giver && u.gift == gift.name)
        {
            unit.count = unit.count.saturating_add(gift.count);
            unit.total = Yuan::from_milli(unit.total.milli.saturating_add(gift.total.milli));
            unit.paid |= gift.paid;
            unit.last = now;
            return None;
        }
        let flushed = if self.units.len() >= GIFTS_MAX {
            let oldest = self
                .units
                .iter()
                .enumerate()
                .min_by_key(|(_, u)| u.first)
                .map(|(index, _)| index);
            oldest.map(|index| self.units.remove(index))
        } else {
            None
        };
        self.units.push(Unit {
            giver,
            who,
            gift: gift.name.clone(),
            count: gift.count,
            total: gift.total,
            paid: gift.paid,
            first: now,
            last: now,
        });
        flushed
    }

    /// 拿出到 `now` 已经结束的，按结束的先后（一样的按第一条的先后）。
    pub(crate) fn close(&mut self, now: u64, window: u64, max: u64) -> Vec<Unit> {
        let (mut done, kept): (Vec<Unit>, Vec<Unit>) = std::mem::take(&mut self.units)
            .into_iter()
            .partition(|u| u.end(window, max) <= now);
        self.units = kept;
        done.sort_by_key(|u| (u.end(window, max), u.first));
        done
    }

    /// 最早一份结束的时刻。
    pub(crate) fn next_end(&self, window: u64, max: u64) -> Option<u64> {
        self.units.iter().map(|u| u.end(window, max)).min()
    }
}

/// 小礼物摘要攒着的人。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Donors {
    /// 上一条摘要以后第一份小礼物进来的时刻；没有就是 `None`。
    since: Option<u64>,
    /// 记着的人，最多 [`DONORS_MAX`] 个。
    givers: Vec<Giver>,
    people: u32,
    /// 名字完整的、不完整的，各最多留摘要要列的那么多个，按先后。
    complete: Vec<String>,
    incomplete: Vec<String>,
    count: u32,
    total: Yuan,
}

impl Donors {
    pub(crate) fn people(&self) -> usize {
        self.givers.len()
    }

    pub(crate) fn names(&self) -> usize {
        self.complete.len() + self.incomplete.len()
    }

    /// 记下一份小礼物。`names` 是摘要最多列几个名字。
    pub(crate) fn add(&mut self, now: u64, unit: &Unit, names: usize) {
        self.since.get_or_insert(now);
        self.count = self.count.saturating_add(unit.count);
        if unit.paid {
            self.total = Yuan::from_milli(self.total.milli.saturating_add(unit.total.milli));
        }
        if self.givers.contains(&unit.giver) {
            return;
        }
        if self.givers.len() < DONORS_MAX {
            self.givers.push(unit.giver.clone());
        }
        // 记满了以后分不出是不是见过，当作新的人。
        self.people = self.people.saturating_add(1);
        let list = if unit.who.name_incomplete {
            &mut self.incomplete
        } else {
            &mut self.complete
        };
        if !unit.who.name.is_empty() && list.len() < names {
            list.push(unit.who.name.clone());
        }
    }

    /// 摘要到点的时刻。
    pub(crate) fn due(&self, every: u64) -> Option<u64> {
        self.since.map(|since| since.saturating_add(every))
    }

    /// 交出摘要、清空。`names` 是最多列几个名字，名字完整的排前面。
    pub(crate) fn take(&mut self, names: usize) -> Option<Digest> {
        self.since?;
        let done = std::mem::take(self);
        let names = done
            .complete
            .into_iter()
            .chain(done.incomplete)
            .take(names)
            .collect();
        Some(Digest::SmallGifts {
            names,
            people: done.people,
            count: done.count,
            total: done.total,
        })
    }
}
