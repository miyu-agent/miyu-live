//! 解析的边界情况。真实报文的样本在 `tests/samples.rs`。

use serde_json::json;

use super::*;
use crate::event::{Badge, MemberTier, User, Yuan};

const CTX: Context = Context {
    streamer: 2001,
    room_id: 5050,
};

fn run(v: &Value) -> Parsed {
    parse(command_name(v).unwrap(), v, &CTX)
}

fn first(v: &Value) -> Event {
    match run(v) {
        Parsed::Events(e) => e[0].clone(),
        other => panic!("{other:?}"),
    }
}

fn varint(mut n: u64, out: &mut Vec<u8>) {
    loop {
        let b = u8::try_from(n & 0x7f).unwrap();
        n >>= 7;
        out.push(if n == 0 { b } else { b | 0x80 });
        if n == 0 {
            return;
        }
    }
}

fn pnum(no: u64, v: u64, out: &mut Vec<u8>) {
    varint(no << 3, out);
    varint(v, out);
}

fn pbytes(no: u64, b: &[u8], out: &mut Vec<u8>) {
    varint((no << 3) | 2, out);
    varint(b.len() as u64, out);
    out.extend_from_slice(b);
}

fn b64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in b.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                s.push(char::from(A[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                s.push('=');
            }
        }
    }
    s
}

#[allow(clippy::needless_pass_by_value)]
fn danmu(uid: Value, name: &str, medal: Value, guard: u64) -> Value {
    json!({"cmd":"DANMU_MSG","info":[[0,1,25,0,1_700_000_000_123_u64,0,0,"",0,0,0,"",0,"{}","{}",{}],"你好",[uid,name,1,0,0,0,0,""],medal,[1],[],0,guard,null,{"ts":1}]})
}

#[test]
fn command_name_takes_part_before_colon() {
    assert_eq!(
        command_name(&json!({"cmd":"DANMU_MSG:4:0:2:2:2:0"})),
        Some("DANMU_MSG")
    );
    assert_eq!(command_name(&json!({"cmd":":x"})), None);
    assert_eq!(command_name(&json!({"cmd":1})), None);
    assert_eq!(run(&json!({"cmd":"NEW_THING:1"})), Parsed::Unknown);
}

#[test]
fn danmu_fields() {
    let Event::Chat(c) = first(&danmu(
        json!(1001),
        "样本观众",
        json!([7, "牌子乙", "别人", 999, 0, "", 0, 0, 0, 0, 0, 1, 3003]),
        2,
    )) else {
        panic!()
    };
    assert_eq!(c.user, User::new(1001, "样本观众".into()));
    assert!(!c.user.name_incomplete && c.is_moderator && !c.is_streamer && !c.emoticon);
    assert_eq!(
        c.badge,
        Some(Badge {
            name: "牌子乙".into(),
            level: 7,
            this_room: false
        })
    );
    assert_eq!(c.member, Some(MemberTier::Admiral));
    assert_eq!(c.time_ms, 1_700_000_000_123);
    let Event::Chat(c) = first(&danmu(json!(0), "样***", json!([]), 0)) else {
        panic!()
    };
    assert!(c.user.name_incomplete && c.badge.is_none() && c.member.is_none());
    // 只靠牌子的主播编号也认得出是这个直播间的。
    let Event::Chat(c) = first(&danmu(
        json!(5),
        "甲",
        json!([3, "牌", ".", 1, 0, "", 0, 0, 0, 0, 0, 1, 2001]),
        0,
    )) else {
        panic!()
    };
    assert!(c.badge.unwrap().this_room);
    assert!(User::new(0, "完整".into()).name_incomplete);
    assert!(User::new(7, "样***".into()).name_incomplete);
    assert!(!User::new(7, "完整".into()).name_incomplete);
}

#[test]
fn danmu_missing_fields_fail_without_defaults() {
    assert_eq!(
        run(&danmu(json!(1), "", json!([]), 0)),
        Parsed::Failed,
        "空昵称"
    );
    assert_eq!(
        run(&danmu(json!("x"), "甲", json!([]), 0)),
        Parsed::Failed,
        "编号不是数"
    );
    assert_eq!(
        run(&json!({"cmd":"DANMU_MSG","info":[[0],"t",[1,"a"]]})),
        Parsed::Failed,
        "缺时刻"
    );
    assert_eq!(run(&json!({"cmd":"DANMU_MSG"})), Parsed::Failed);
}

#[test]
fn interact_v2_protobuf() {
    let mk = |uid: Option<u64>, name: Option<&str>, t: u64| {
        let mut b = Vec::new();
        if let Some(u) = uid {
            pnum(1, u, &mut b);
        }
        if let Some(n) = name {
            pbytes(2, n.as_bytes(), &mut b);
        }
        pnum(5, t, &mut b);
        json!({"cmd":"INTERACT_WORD_V2","data":{"pb":b64(&b)}})
    };
    assert_eq!(
        first(&mk(None, Some("样***"), 1)),
        Event::Enter(User::new(0, "样***".into()))
    );
    assert_eq!(
        first(&mk(Some(1001), Some("甲"), 2)),
        Event::Follow(User::new(1001, "甲".into()))
    );
    assert!(matches!(
        first(&mk(Some(1), Some("甲"), 3)),
        Event::Share(_)
    ));
    assert_eq!(run(&mk(Some(1), Some("甲"), 9)), Parsed::Ignored);
    assert_eq!(run(&mk(Some(1), None, 1)), Parsed::Failed);
    assert_eq!(
        run(&json!({"cmd":"INTERACT_WORD_V2","data":{"pb":"%%%"}})),
        Parsed::Failed
    );
    assert_eq!(
        run(&json!({"cmd":"INTERACT_WORD_V2","data":{"pb":"/w=="}})),
        Parsed::Failed,
        "截断的 varint"
    );
    assert_eq!(
        run(&json!({"cmd":"INTERACT_WORD","data":{"uid":1}})),
        Parsed::Failed
    );
}

fn gift_item(name: &str, num: u64, price: u64, coin: &str) -> Vec<u8> {
    let mut i = Vec::new();
    pnum(1, 31164, &mut i);
    pbytes(2, name.as_bytes(), &mut i);
    pnum(3, num, &mut i);
    pnum(5, price, &mut i);
    pbytes(8, coin.as_bytes(), &mut i);
    pbytes(12, b"batch:gift:combo_id:x", &mut i);
    i
}

fn gift_v2(items: &[Vec<u8>]) -> Value {
    let mut b = Vec::new();
    pnum(1, 1001, &mut b);
    pbytes(2, "甲".as_bytes(), &mut b);
    for it in items {
        pbytes(10, it, &mut b);
    }
    json!({"cmd":"SEND_GIFT_V2","data":{"pb":b64(&b)}})
}

#[test]
fn gift_v2_prices_in_yuan() {
    let v = gift_v2(&[
        gift_item("人气票", 3, 100, "gold"),
        gift_item("辣条", 5, 100, "silver"),
    ]);
    let Parsed::Events(e) = run(&v) else { panic!() };
    let (Event::Gift(a), Event::Gift(b)) = (&e[0], &e[1]) else {
        panic!()
    };
    assert_eq!((a.count, a.total, a.paid), (3, Yuan::from_milli(300), true));
    assert!((a.total.as_f64() - 0.3).abs() < 1e-9);
    assert_eq!((b.total, b.paid), (Yuan::default(), false), "银瓜子免费");
    assert_eq!(a.combo_id.as_deref(), Some("batch:gift:combo_id:x"));
    assert_eq!(run(&gift_v2(&[])), Parsed::Failed);
    assert_eq!(
        run(&gift_v2(&[gift_item("x", 0, 100, "gold")])),
        Parsed::Failed,
        "数量 0"
    );
    assert_eq!(
        run(&gift_v2(&[gift_item("x", 1, 100, "")])),
        Parsed::Failed,
        "缺币种"
    );
}

#[test]
fn json_money_commands_require_fields() {
    let g = json!({"cmd":"SEND_GIFT","data":{"uid":1,"uname":"甲","giftName":"花","num":2,"price":500,"coin_type":"gold"}});
    let Event::Gift(x) = first(&g) else { panic!() };
    assert_eq!((x.total, x.combo_id), (Yuan::from_yuan(1), None));
    let mut no_name = g.clone();
    no_name["data"].as_object_mut().unwrap().remove("uname");
    assert_eq!(run(&no_name), Parsed::Failed, "不用「?」冒充昵称");
    let mut no_gift = g.clone();
    no_gift["data"].as_object_mut().unwrap().remove("giftName");
    assert_eq!(run(&no_gift), Parsed::Failed, "不用「礼物」冒充礼物名");
    assert_eq!(
        run(
            &json!({"cmd":"SUPER_CHAT_MESSAGE","data":{"id":1,"uid":1,"user_info":{"uname":"甲"},"message":"m"}})
        ),
        Parsed::Failed
    );
    let sc = json!({"cmd":"SUPER_CHAT_MESSAGE","data":{"id":"9","uid":1,"user_info":{"uname":"甲"},"message":"m","price":50}});
    assert!(
        matches!(first(&sc), Event::SuperChat(s) if s.price == Yuan::from_yuan(50) && s.id == 9)
    );
    let guard = |lvl: u64| json!({"cmd":"GUARD_BUY","data":{"uid":1,"username":"甲","guard_level":lvl,"num":3,"price":1_998_000}});
    assert!(
        matches!(first(&guard(1)), Event::Membership(m) if m.tier == MemberTier::Governor && m.months == 3 && m.price == Yuan::from_yuan(1998))
    );
    assert_eq!(run(&guard(0)), Parsed::Failed);
    assert_eq!(run(&json!({"cmd":"COMBO_SEND"})), Parsed::Failed);
}

#[test]
fn counts_and_ignored() {
    assert_eq!(
        first(&json!({"cmd":"WATCHED_CHANGE","data":{"num":"12"}})),
        Event::Count {
            kind: CountKind::Watched,
            value: 12
        }
    );
    assert_eq!(
        run(&json!({"cmd":"ONLINE_RANK_COUNT","data":{}})),
        Parsed::Failed
    );
    assert_eq!(
        run(&json!({"cmd":"LOG_IN_NOTICE","data":{}})),
        Parsed::Ignored
    );
    let (cmd, p) = parse_message(b"not json", &CTX);
    assert_eq!((cmd, p), (None, Parsed::Failed));
    let (cmd, p) = parse_message(br#"{"cmd":"LIVE"}"#, &CTX);
    assert_eq!(
        (cmd.as_deref(), p),
        (Some("LIVE"), Parsed::Events(vec![Event::LiveStart]))
    );
}

#[test]
fn base64_and_protobuf_reader() {
    assert_eq!(pb::base64("5Lit").as_deref(), Some("中".as_bytes()));
    assert_eq!(pb::base64("YQ==").as_deref(), Some(&b"a"[..]));
    assert!(pb::base64("a b").is_none());
    assert!(pb::fields(&[0x0a, 0x05, 1]).is_none(), "长度超出");
    assert!(pb::fields(&[0x0b]).is_none(), "不认识的线型");
    let f = pb::fields(&[0x09, 1, 2, 3, 4, 5, 6, 7, 8, 0x15, 1, 2, 3, 4, 0x18, 7]).unwrap();
    assert_eq!(pb::num(&f, 3), 7, "跳过 64 位和 32 位的定长字段");
}
