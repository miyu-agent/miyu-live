//! 有些命令把数据放在 `data.pb` 里：base64 编码的 protobuf。这里只读用得到的几种字段，读不懂就交回 `None`。

/// 一个字段的值。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Val<'a> {
    Num(u64),
    Bytes(&'a [u8]),
}

/// 解标准 base64（可以有 `=` 补位）。
pub(crate) fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    for b in text.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((acc >> bits) & 0xff).ok()?);
        }
    }
    Some(out)
}

fn varint(b: &[u8], at: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let x = *b.get(*at)?;
        *at += 1;
        v |= u64::from(x & 0x7f) << shift;
        if x & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// 把一段 protobuf 切成（字段号，值）。格式不对交回 `None`。
pub(crate) fn fields(b: &[u8]) -> Option<Vec<(u64, Val<'_>)>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < b.len() {
        let key = varint(b, &mut at)?;
        let (no, wire) = (key >> 3, key & 7);
        match wire {
            0 => out.push((no, Val::Num(varint(b, &mut at)?))),
            2 => {
                let n = usize::try_from(varint(b, &mut at)?).ok()?;
                let end = at.checked_add(n)?;
                out.push((no, Val::Bytes(b.get(at..end)?)));
                at = end;
            }
            1 => at = at.checked_add(8).filter(|&e| e <= b.len())?,
            5 => at = at.checked_add(4).filter(|&e| e <= b.len())?,
            _ => return None,
        }
    }
    Some(out)
}

/// 取一个数字字段；protobuf 里没写的数字字段就是 0。
pub(crate) fn num(f: &[(u64, Val<'_>)], no: u64) -> u64 {
    f.iter()
        .find_map(|(n, v)| match v {
            Val::Num(x) if *n == no => Some(*x),
            _ => None,
        })
        .unwrap_or(0)
}

/// 取一个字符串字段（非空、是 UTF-8）。
pub(crate) fn text<'a>(f: &[(u64, Val<'a>)], no: u64) -> Option<&'a str> {
    f.iter().find_map(|(n, v)| match v {
        Val::Bytes(b) if *n == no => std::str::from_utf8(b).ok().filter(|s| !s.is_empty()),
        _ => None,
    })
}

/// `data.pb` 解出来的字段。
pub(crate) fn data_pb(v: &serde_json::Value) -> Option<Vec<u8>> {
    base64(v.pointer("/data/pb")?.as_str()?)
}

/// 取同一个字段号的全部子消息。
pub(crate) fn all<'a>(f: &[(u64, Val<'a>)], no: u64) -> Vec<&'a [u8]> {
    f.iter()
        .filter_map(|(n, v)| match v {
            Val::Bytes(b) if *n == no => Some(*b),
            _ => None,
        })
        .collect()
}
