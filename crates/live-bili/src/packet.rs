//! 弹幕连接的二进制包：16 字节的大端包头、两种压缩、按长度切包。
//!
//! 一个 WebSocket 帧里可以拼着几个包；压缩包解开以后里面又是几个包。所有长度都有上限，
//! 超过上限的包丢掉并记数，不让一个坏包把内存吃光。

use std::io::Read;

/// 包头的长度。
pub(crate) const HEADER_LEN: usize = 16;

/// 心跳（客户端发）。
pub(crate) const OP_HEARTBEAT: u32 = 2;
/// 心跳的回复，正文是 4 字节的大端数。
pub(crate) const OP_HEARTBEAT_REPLY: u32 = 3;
/// 业务报文，正文是 JSON（可能压缩）。
pub(crate) const OP_MESSAGE: u32 = 5;
/// 认证（客户端发）。
pub(crate) const OP_AUTH: u32 = 7;
/// 认证的回复。
pub(crate) const OP_AUTH_REPLY: u32 = 8;

/// 正文不压缩的 JSON。
pub(crate) const VER_PLAIN_JSON: u16 = 0;
/// 心跳和认证用的版本。
pub(crate) const VER_CLIENT: u16 = 1;
/// zlib 压缩。
pub(crate) const VER_ZLIB: u16 = 2;
/// brotli 压缩。
pub(crate) const VER_BROTLI: u16 = 3;

/// 包的几种上限。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// 单个包（含包头）最长多少字节。
    pub max_packet: usize,
    /// 一个帧里所有压缩包解开以后加起来最多多少字节。
    pub max_inflated: usize,
    /// 压缩包里再套压缩包，最多套几层（1 表示只解一层）。
    pub max_depth: u8,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_packet: 1 << 20,
            max_inflated: 8 << 20,
            max_depth: 2,
        }
    }
}

/// 切出来的一个包。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Packet {
    pub ver: u16,
    pub op: u32,
    pub body: Vec<u8>,
}

/// 解一个帧时丢掉的东西和见到的压缩方式，由调用的人并进总的记数。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Tally {
    /// 包头里的长度和帧对不上，整帧丢掉。
    pub bad_frames: u64,
    /// 超过单包上限的包。
    pub oversize: u64,
    /// 解压失败的包。
    pub inflate_failed: u64,
    /// 解压以后超过上限的包。
    pub inflate_too_large: u64,
    /// 套得太深的包。
    pub too_deep: u64,
    /// 认不出版本号的包。
    pub unknown_ver: u64,
    /// 各种版本各见到多少个包：下标 0 到 3，就是版本号。
    pub by_ver: [u64; 4],
}

/// 编一个包。
pub(crate) fn encode(op: u32, ver: u16, body: &[u8]) -> Vec<u8> {
    let total = u32::try_from(HEADER_LEN + body.len()).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(HEADER_LEN + body.len());
    out.extend_from_slice(&total.to_be_bytes());
    out.extend_from_slice(&16u16.to_be_bytes());
    out.extend_from_slice(&ver.to_be_bytes());
    out.extend_from_slice(&op.to_be_bytes());
    out.extend_from_slice(&1u32.to_be_bytes());
    out.extend_from_slice(body);
    out
}

fn be_u32(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at + 4)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn be_u16(b: &[u8], at: usize) -> Option<u16> {
    let s = b.get(at..at + 2)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
}

/// 把一段字节按包头里的长度切成包。长度有一处不对就整段作废，交回 `None`。
/// 超过单包上限的包跳过并记数（它的长度本身是对的，所以后面的包还能切）。
/// 交回的每一项是（这个包的原始字节在 `data` 里的范围，包）。
fn split(
    data: &[u8],
    limits: &Limits,
    tally: &mut Tally,
) -> Option<Vec<(std::ops::Range<usize>, Packet)>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < data.len() {
        let total = usize::try_from(be_u32(data, at)?).ok()?;
        let header = usize::from(be_u16(data, at + 4)?);
        let ver = be_u16(data, at + 6)?;
        let op = be_u32(data, at + 8)?;
        if header < HEADER_LEN || total < header || total > data.len() - at {
            return None;
        }
        if total > limits.max_packet {
            tally.oversize += 1;
        } else {
            let body = data[at + header..at + total].to_vec();
            out.push((at..at + total, Packet { ver, op, body }));
        }
        at += total;
    }
    Some(out)
}

/// 解压，边解边数，超过 `budget` 就停下交回 `Err(true)`；解压出错交回 `Err(false)`。
fn inflate(ver: u16, body: &[u8], budget: usize) -> Result<Vec<u8>, bool> {
    let cap = u64::try_from(budget).unwrap_or(u64::MAX).saturating_add(1);
    let mut out = Vec::new();
    let read = if ver == VER_ZLIB {
        flate2::read::ZlibDecoder::new(body)
            .take(cap)
            .read_to_end(&mut out)
    } else {
        brotli_decompressor::Decompressor::new(body, 4096)
            .take(cap)
            .read_to_end(&mut out)
    };
    match read {
        Err(_) => Err(false),
        Ok(n) if n > budget => Err(true),
        Ok(_) => Ok(out),
    }
}

/// 解一个 WebSocket 帧：切包、解压、再切，交回不压缩的包。
/// `on_compressed` 收到每个压缩包的原始字节（含包头），录报文的工具用它。
pub(crate) fn decode_frame(
    frame: &[u8],
    limits: &Limits,
    tally: &mut Tally,
    on_compressed: &mut dyn FnMut(&[u8]),
) -> Vec<Packet> {
    let mut out = Vec::new();
    let mut budget = limits.max_inflated;
    let Some(packets) = split(frame, limits, tally) else {
        tally.bad_frames += 1;
        return out;
    };
    for (range, packet) in packets {
        if matches!(packet.ver, VER_ZLIB | VER_BROTLI) {
            on_compressed(&frame[range]);
        }
        expand(packet, limits, tally, 0, &mut budget, &mut out);
    }
    out
}

fn expand(
    packet: Packet,
    limits: &Limits,
    tally: &mut Tally,
    depth: u8,
    budget: &mut usize,
    out: &mut Vec<Packet>,
) {
    let slot = usize::from(packet.ver);
    if let Some(n) = tally.by_ver.get_mut(slot) {
        *n += 1;
    }
    match packet.ver {
        VER_PLAIN_JSON | VER_CLIENT => out.push(packet),
        VER_ZLIB | VER_BROTLI => {
            if depth >= limits.max_depth {
                tally.too_deep += 1;
                return;
            }
            let plain = match inflate(packet.ver, &packet.body, *budget) {
                Ok(plain) => plain,
                Err(true) => {
                    tally.inflate_too_large += 1;
                    return;
                }
                Err(false) => {
                    tally.inflate_failed += 1;
                    return;
                }
            };
            *budget -= plain.len();
            let Some(inner) = split(&plain, limits, tally) else {
                tally.bad_frames += 1;
                return;
            };
            for (_, p) in inner {
                expand(p, limits, tally, depth + 1, budget, out);
            }
        }
        _ => tally.unknown_ver += 1,
    }
}

/// 心跳回复里的 4 字节大端数。
pub(crate) fn heartbeat_value(body: &[u8]) -> Option<u64> {
    be_u32(body, 0).map(u64::from)
}

#[cfg(test)]
mod tests;
