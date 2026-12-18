//! 刷屏合并的表：归一以后的句子 → 这个窗口里多少人、多少条。窗口从这一句第一次出现起算，到点就结束，表里最多
//! [`crate::ECHO_MAX`] 句，多了丢最旧的。

use std::collections::VecDeque;

use crate::{Digest, ECHO_IDS_MAX, ECHO_MAX, TEXT_MAX, text::clip};

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    key: String,
    /// 窗口里第一条的原文。
    text: String,
    first: u64,
    people: u32,
    messages: u32,
    /// 见过的非 0 的用户编号，最多 [`ECHO_IDS_MAX`] 个。
    ids: Vec<u64>,
}

/// 记下一条的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Noted {
    /// 窗口里的第一条，照常往下走；`evicted` 是表满了丢掉了最旧的一句。
    First { evicted: bool },
    /// 重复的，只记数。
    Repeat,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Echo {
    /// 按第一次出现的先后排（时间不往回走，所以也是按窗口结束的先后）。
    entries: VecDeque<Entry>,
}

impl Echo {
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn ids(&self) -> usize {
        self.entries.iter().map(|e| e.ids.len()).sum()
    }

    /// 记下一条。`key` 是归一以后的句子，`id` 是发的人的编号。
    pub(crate) fn note(&mut self, now: u64, key: &str, text: &str, id: u64) -> Noted {
        let key = clip(key, TEXT_MAX);
        if let Some(entry) = self.entries.iter_mut().find(|e| e.key == key) {
            entry.messages = entry.messages.saturating_add(1);
            if id == 0 {
                // 编号是 0（匿名连接）分不出人，照条数算。
                entry.people = entry.people.saturating_add(1);
            } else if !entry.ids.contains(&id) {
                if entry.ids.len() < ECHO_IDS_MAX {
                    entry.ids.push(id);
                }
                // 记满了以后分不出是不是见过，当作新的人。
                entry.people = entry.people.saturating_add(1);
            }
            return Noted::Repeat;
        }
        let mut evicted = false;
        while self.entries.len() >= ECHO_MAX {
            self.entries.pop_front();
            evicted = true;
        }
        self.entries.push_back(Entry {
            key,
            text: clip(text, TEXT_MAX),
            first: now,
            people: 1,
            messages: 1,
            ids: if id == 0 { Vec::new() } else { vec![id] },
        });
        Noted::First { evicted }
    }

    /// 结束到 `now` 已经满了 `window` 的窗口；满 `from` 人的交出摘要。
    pub(crate) fn expire(&mut self, now: u64, window: u64, from: u32) -> Vec<Digest> {
        let mut out = Vec::new();
        while let Some(entry) = self.entries.front() {
            if entry.first.saturating_add(window) > now {
                break;
            }
            let Some(entry) = self.entries.pop_front() else {
                break;
            };
            if entry.people >= from {
                out.push(Digest::Echo {
                    text: entry.text,
                    people: entry.people,
                    messages: entry.messages,
                });
            }
        }
        out
    }

    /// 最早一个窗口结束的时刻。
    pub(crate) fn next_end(&self, window: u64) -> Option<u64> {
        self.entries.front().map(|e| e.first.saturating_add(window))
    }
}
