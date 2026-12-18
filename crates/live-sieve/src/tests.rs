//! 施工单 LV-8 第二节丙：每一条规则至少一个测试。这里是共用的小工具，测试分在下面几个文件里。

mod budget;
mod chats;
mod gifts;
mod limits;
mod money;
mod spam;

use live_event::{Badge, Chat, Event, Gift, MemberTier, Membership, SuperChat, User, Yuan};

use crate::{Config, Digest, Input, Line, Output, Sieve};

pub(crate) fn user(id: u64, name: &str) -> User {
    User::new(id, name.to_string())
}

pub(crate) fn chat(id: u64, name: &str, text: &str) -> Chat {
    Chat {
        user: user(id, name),
        text: text.to_string(),
        emoticon: false,
        badge: None,
        member: None,
        is_streamer: false,
        is_moderator: false,
        time_ms: 0,
    }
}

pub(crate) fn said(id: u64, name: &str, text: &str) -> Event {
    Event::Chat(chat(id, name, text))
}

pub(crate) fn gift(id: u64, name: &str, gift: &str, count: u32, milli: u64) -> Event {
    Event::Gift(Gift {
        user: user(id, name),
        name: gift.to_string(),
        count,
        total: Yuan::from_milli(milli),
        paid: milli > 0,
        combo_id: None,
    })
}

pub(crate) fn super_chat(id: u64, name: &str, text: &str, yuan: u64) -> Event {
    Event::SuperChat(SuperChat {
        user: user(id, name),
        text: text.to_string(),
        price: Yuan::from_yuan(yuan),
        id,
    })
}

pub(crate) fn membership(id: u64, name: &str) -> Event {
    Event::Membership(Membership {
        user: user(id, name),
        tier: MemberTier::Captain,
        months: 1,
        price: Yuan::from_yuan(138),
    })
}

pub(crate) fn badge(level: u32, this_room: bool) -> Badge {
    Badge {
        name: "牌子".into(),
        level,
        this_room,
    }
}

/// 照时刻喂一串事件：每个事件以前先把到点的 `Tick` 交了；最后一直交 `Tick` 到 `until`。每一次 `handle` 以后检查
/// `deadline()` 晚于现在。交回所有输出和它们出来的时刻。
pub(crate) fn drive(sieve: &mut Sieve, events: &[(u64, Event)], until: u64) -> Vec<(u64, Output)> {
    let mut out = Vec::new();
    let handle = |sieve: &mut Sieve, at: u64, input: Input, out: &mut Vec<(u64, Output)>| {
        for o in sieve.handle(at, input) {
            out.push((at, o));
        }
        if let Some(due) = sieve.deadline() {
            assert!(due > at, "deadline {due} 不晚于 {at}");
        }
    };
    for (at, event) in events {
        while let Some(due) = sieve.deadline().filter(|due| due <= at) {
            handle(sieve, due, Input::Tick, &mut out);
        }
        handle(sieve, *at, Input::Event(event.clone()), &mut out);
    }
    while let Some(due) = sieve.deadline().filter(|due| *due <= until) {
        handle(sieve, due, Input::Tick, &mut out);
    }
    out
}

/// 用 `config` 建一个筛子，喂完一串事件。
pub(crate) fn run(
    config: Config,
    events: &[(u64, Event)],
    until: u64,
) -> (Sieve, Vec<(u64, Output)>) {
    let mut sieve = Sieve::new(config);
    let out = drive(&mut sieve, events, until);
    (sieve, out)
}

pub(crate) fn lines(out: &[(u64, Output)]) -> Vec<(u64, &Line)> {
    out.iter()
        .filter_map(|(at, o)| match o {
            Output::Line(line) => Some((*at, line)),
            _ => None,
        })
        .collect()
}

pub(crate) fn digests(out: &[(u64, Output)]) -> Vec<(u64, &Digest)> {
    out.iter()
        .filter_map(|(at, o)| match o {
            Output::Digest(d) => Some((*at, d)),
            _ => None,
        })
        .collect()
}

pub(crate) fn texts(out: &[(u64, Output)]) -> Vec<&str> {
    lines(out).iter().map(|(_, l)| l.text.as_str()).collect()
}

pub(crate) fn config_with(f: impl FnOnce(&mut Config)) -> Config {
    let mut c = Config::default();
    f(&mut c);
    c
}

#[test]
fn deadline_is_none_when_nothing_waits_and_tick_does_nothing() {
    let mut sieve = Sieve::new(Config::default());
    assert_eq!(sieve.deadline(), None);
    assert!(sieve.handle(5, Input::Tick).is_empty());
    assert_eq!(
        sieve.handle(5, Input::Event(said(1, "甲", "你好"))).len(),
        1
    );
    assert_eq!(sieve.deadline(), Some(15_005), "刷屏窗口");
}

#[test]
fn clock_going_back_is_counted_and_treated_as_the_last_time() {
    let mut sieve = Sieve::new(Config::default());
    sieve.handle(10_000, Input::Event(said(1, "甲", "一句话")));
    let out = sieve.handle(9_000, Input::Event(said(2, "乙", "另一句")));
    assert_eq!(sieve.stats().clock_back, 1);
    assert!(matches!(&out[..], [Output::Line(line)] if line.at == 10_000));
}
