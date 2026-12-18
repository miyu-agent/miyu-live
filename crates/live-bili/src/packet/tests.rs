use std::io::Write;

use super::*;

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

/// 手写的 brotli 流：一个未压缩的元块（RFC 7932 第 9.2 节），不依赖 brotli 的编码器。
fn brotli_stored(data: &[u8]) -> Vec<u8> {
    assert!(!data.is_empty() && data.len() <= 65536);
    let mut bits: Vec<bool> = Vec::new();
    let push = |bits: &mut Vec<bool>, v: u32, n: u32| {
        for i in 0..n {
            bits.push((v >> i) & 1 == 1);
        }
    };
    push(&mut bits, 0, 1); // WBITS = 16
    push(&mut bits, 0, 1); // ISLAST = 0
    push(&mut bits, 0, 2); // MNIBBLES = 4
    push(&mut bits, u32::try_from(data.len() - 1).unwrap(), 16); // MLEN - 1
    push(&mut bits, 1, 1); // ISUNCOMPRESSED
    while !bits.len().is_multiple_of(8) {
        bits.push(false);
    }
    let mut out: Vec<u8> = bits
        .chunks(8)
        .map(|c| {
            c.iter()
                .enumerate()
                .fold(0u8, |a, (i, &b)| a | (u8::from(b) << i))
        })
        .collect();
    out.extend_from_slice(data);
    out.push(0b11); // ISLAST = 1, ISLASTEMPTY = 1
    out
}

fn msg(json: &str) -> Vec<u8> {
    encode(OP_MESSAGE, VER_PLAIN_JSON, json.as_bytes())
}

fn decode(frame: &[u8], limits: &Limits) -> (Vec<Packet>, Tally, usize) {
    let mut t = Tally::default();
    let mut seen = 0;
    let out = decode_frame(frame, limits, &mut t, &mut |_| seen += 1);
    (out, t, seen)
}

#[test]
fn encode_then_split_roundtrip() {
    let b = encode(OP_AUTH, VER_CLIENT, br#"{"a":1}"#);
    assert_eq!(&b[..4], &23u32.to_be_bytes());
    assert_eq!(&b[4..6], &16u16.to_be_bytes());
    let (p, t, _) = decode(&b, &Limits::default());
    assert_eq!(
        p,
        vec![Packet {
            ver: 1,
            op: OP_AUTH,
            body: br#"{"a":1}"#.to_vec()
        }]
    );
    assert_eq!(t.by_ver, [0, 1, 0, 0]);
}

#[test]
fn several_packets_in_one_frame_are_cut_by_length() {
    let mut f = msg(r#"{"cmd":"A"}"#);
    f.extend(msg(r#"{"cmd":"BB"}"#));
    f.extend(encode(OP_HEARTBEAT_REPLY, VER_CLIENT, &[0, 0, 0, 7]));
    let (p, _, _) = decode(&f, &Limits::default());
    assert_eq!(p.len(), 3);
    assert_eq!(p[1].body, br#"{"cmd":"BB"}"#);
    assert_eq!(heartbeat_value(&p[2].body), Some(7));
}

#[test]
fn bad_length_drops_whole_frame() {
    let mut f = msg(r#"{"cmd":"A"}"#);
    let mut bad = msg(r#"{"cmd":"B"}"#);
    bad[3] = bad[3].wrapping_add(5); // 长度比实际多
    f.extend(bad);
    let (p, t, _) = decode(&f, &Limits::default());
    assert!(p.is_empty(), "前面那个好包也要跟着整帧丢");
    assert_eq!(t.bad_frames, 1);

    let mut short = msg(r#"{"cmd":"A"}"#);
    short[5] = 8; // 包头长度小于 16
    assert_eq!(decode(&short, &Limits::default()).1.bad_frames, 1);
    assert_eq!(decode(&[0, 0, 0], &Limits::default()).1.bad_frames, 1);
}

#[test]
fn oversize_packet_is_skipped_but_rest_kept() {
    let limits = Limits {
        max_packet: 40,
        ..Limits::default()
    };
    let mut f = msg(&format!(r#"{{"cmd":"{}"}}"#, "X".repeat(40)));
    f.extend(msg(r#"{"cmd":"A"}"#));
    let (p, t, _) = decode(&f, &limits);
    assert_eq!(t.oversize, 1);
    assert_eq!(p.len(), 1);
}

#[test]
fn zlib_and_brotli_both_expand_to_inner_packets() {
    let mut inner = msg(r#"{"cmd":"A"}"#);
    inner.extend(msg(r#"{"cmd":"B"}"#));
    for (ver, body) in [
        (VER_ZLIB, zlib(&inner)),
        (VER_BROTLI, brotli_stored(&inner)),
    ] {
        let f = encode(OP_MESSAGE, ver, &body);
        let (p, t, seen) = decode(&f, &Limits::default());
        assert_eq!(p.len(), 2, "ver {ver}");
        assert_eq!(p[0].body, br#"{"cmd":"A"}"#);
        assert_eq!(seen, 1, "压缩包要交给旁路");
        assert_eq!(t.by_ver[usize::from(ver)], 1);
        assert_eq!(t.by_ver[0], 2);
    }
}

#[test]
fn inflate_is_capped_while_streaming() {
    let inner = msg(&format!(r#"{{"cmd":"{}"}}"#, "A".repeat(5000)));
    let limits = Limits {
        max_inflated: 1000,
        ..Limits::default()
    };
    for ver in [VER_ZLIB, VER_BROTLI] {
        let body = if ver == VER_ZLIB {
            zlib(&inner)
        } else {
            brotli_stored(&inner)
        };
        let (p, t, _) = decode(&encode(OP_MESSAGE, ver, &body), &limits);
        assert!(p.is_empty());
        assert_eq!(t.inflate_too_large, 1, "ver {ver}");
    }
    // 预算是一个帧共用的：两个各 600 字节的压缩包，第二个超了。
    let small = msg(&format!(r#"{{"cmd":"{}"}}"#, "A".repeat(570)));
    let one = encode(OP_MESSAGE, VER_ZLIB, &zlib(&small));
    let mut two = one.clone();
    two.extend(one);
    let (p, t, _) = decode(&two, &limits);
    assert_eq!((p.len(), t.inflate_too_large), (1, 1));
}

#[test]
fn nesting_deeper_than_limit_is_dropped() {
    let inner = msg(r#"{"cmd":"A"}"#);
    let lvl1 = encode(OP_MESSAGE, VER_ZLIB, &zlib(&inner));
    let lvl2 = encode(OP_MESSAGE, VER_ZLIB, &zlib(&lvl1));
    let lvl3 = encode(OP_MESSAGE, VER_ZLIB, &zlib(&lvl2));
    let limits = Limits {
        max_depth: 2,
        ..Limits::default()
    };
    assert_eq!(decode(&lvl2, &limits).0.len(), 1);
    let (p, t, _) = decode(&lvl3, &limits);
    assert!(p.is_empty());
    assert_eq!(t.too_deep, 1);
}

#[test]
fn garbage_and_unknown_versions_are_counted() {
    let f = encode(OP_MESSAGE, VER_ZLIB, b"not zlib at all");
    assert_eq!(decode(&f, &Limits::default()).1.inflate_failed, 1);
    let f = encode(OP_MESSAGE, VER_BROTLI, &[0xff; 20]);
    assert_eq!(decode(&f, &Limits::default()).1.inflate_failed, 1);
    let f = encode(OP_MESSAGE, 9, b"{}");
    assert_eq!(decode(&f, &Limits::default()).1.unknown_ver, 1);
    // 解压出来的东西切不开，也按坏帧记。
    let f = encode(OP_MESSAGE, VER_ZLIB, &zlib(b"short"));
    assert_eq!(decode(&f, &Limits::default()).1.bad_frames, 1);
}

#[test]
fn heartbeat_value_needs_four_bytes() {
    assert_eq!(heartbeat_value(&[0, 0, 1, 0]), Some(256));
    assert_eq!(heartbeat_value(&[1, 2]), None);
}

/// 录下来的压缩包：前 4 个原样（只装数值类命令），第 5 个是用换过昵称的报文重新压的。
#[test]
fn recorded_brotli_packets_expand() {
    let text = include_str!("../../tests/data/compressed.hex");
    let mut inner = Vec::new();
    let mut t = Tally::default();
    for line in text.lines() {
        let raw: Vec<u8> = (0..line.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&line[i..i + 2], 16).unwrap())
            .collect();
        let mut seen = 0;
        let out = decode_frame(&raw, &Limits::default(), &mut t, &mut |_| seen += 1);
        assert_eq!(seen, 1);
        inner.push(out.len());
        for p in out {
            assert_eq!((p.ver, p.op), (VER_PLAIN_JSON, OP_MESSAGE));
            let v: serde_json::Value = serde_json::from_slice(&p.body).unwrap();
            assert!(v["cmd"].is_string());
        }
    }
    assert_eq!(inner, vec![1, 1, 1, 2, 3]);
    assert_eq!(t.by_ver, [8, 0, 0, 5]);
    assert_eq!(
        t,
        Tally {
            by_ver: [8, 0, 0, 5],
            ..Tally::default()
        }
    );
}
