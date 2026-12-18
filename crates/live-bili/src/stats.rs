//! 记数：丢了多少、每种命令多少条、重连几次。供以后看漏了什么。

use std::collections::BTreeMap;

use crate::packet::Tally;

/// 按名字记数的表最多记这么多种名字；再来新名字记进 `overflow`。
pub const NAME_TABLE_CAP: usize = 256;

/// 有上限的按名字记数的表。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NameCounts {
    /// 名字 → 条数。
    pub counts: BTreeMap<String, u64>,
    /// 表满以后新名字的条数。
    pub overflow: u64,
}

impl NameCounts {
    /// 记一条。名字太长的截到 64 字节。
    pub fn add(&mut self, name: &str) {
        if let Some(n) = self.counts.get_mut(name) {
            *n += 1;
        } else if self.counts.len() < NAME_TABLE_CAP {
            let mut end = name.len().min(64);
            while !name.is_char_boundary(end) {
                end -= 1;
            }
            *self.counts.entry(name[..end].to_string()).or_default() += 1;
        } else {
            self.overflow += 1;
        }
    }

    /// 一共多少条。
    #[must_use]
    pub fn total(&self) -> u64 {
        self.counts.values().sum::<u64>() + self.overflow
    }
}

/// 一个连接线程从开始到现在的记数。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stats {
    /// 收到的 WebSocket 帧。
    pub frames: u64,
    /// 各种版本的包各多少个：0 不压缩的 JSON，1 心跳和认证，2 zlib，3 brotli。
    pub packets_by_ver: [u64; 4],
    /// 长度对不上整帧丢掉的帧。
    pub bad_frames: u64,
    /// 超过单包上限丢掉的包。
    pub oversize: u64,
    /// 解压失败丢掉的包。
    pub inflate_failed: u64,
    /// 解压以后超过上限丢掉的包。
    pub inflate_too_large: u64,
    /// 套得太深丢掉的包。
    pub too_deep: u64,
    /// 版本号认不出丢掉的包。
    pub unknown_ver: u64,
    /// 正文不是 JSON 或者没有 `cmd` 的报文。
    pub bad_json: u64,
    /// 每种命令收到多少条（冒号前面的部分）。
    pub commands: NameCounts,
    /// 不认识的命令。
    pub unknown: NameCounts,
    /// 认识但缺必要字段、丢掉的命令。
    pub failed: NameCounts,
    /// 认证成功的次数。
    pub connects: u64,
    /// 断开的次数（每次断开以后都会重连，除非叫停）。
    pub disconnects: u64,
    /// 通道满了丢掉的普通事件。
    pub events_dropped: u64,
    /// 通道满到上限几倍、只好丢掉的不能丢的事件（正常用法下应该一直是 0）。
    pub kept_events_dropped: u64,
}

impl Stats {
    pub(crate) fn merge_tally(&mut self, t: &Tally) {
        for (a, b) in self.packets_by_ver.iter_mut().zip(t.by_ver.iter()) {
            *a += b;
        }
        self.bad_frames += t.bad_frames;
        self.oversize += t.oversize;
        self.inflate_failed += t.inflate_failed;
        self.inflate_too_large += t.inflate_too_large;
        self.too_deep += t.too_deep;
        self.unknown_ver += t.unknown_ver;
    }
}
