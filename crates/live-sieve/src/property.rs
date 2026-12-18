//! 性质测试（施工单 LV-8 第四节第 2 条），写法同语音仓库场控的 `property.rs`：带种子的随机数生成事件序列，照时刻喂给
//! 筛子，到点交 `Tick`，然后检查：
//!
//! - 付费到了门槛的事件一条不丢，金额合计前后相等。
//! - 任意一分钟（滑动的）里占普通预算出去的不超过每分钟的条数加攒的上限，叫了名字的同理。
//! - 主播的弹幕一条不丢。
//! - 一万条随机事件以后各表各池不超过上限；每一次 `handle` 以后 `deadline()` 晚于现在。

mod check;

use live_event::{
    Badge, Chat, Connection, CountKind, Event, Gift, MemberTier, Membership, SuperChat, User, Yuan,
};

use crate::rng::Rng;
use crate::{
    Budget, Config, DONORS_MAX, ECHO_IDS_MAX, ECHO_MAX, GIFTS_MAX, Input, Output, POOL_MAX, Sieve,
    TRACE_MAX,
};
use check::{check_budget, check_money, check_streamer};

/// 一次运行的记录：进来的事件、出去的东西，都带时刻。
pub(crate) struct Record {
    pub(crate) events: Vec<(u64, Event)>,
    pub(crate) outputs: Vec<(u64, Output)>,
}

const TEXTS: &[&str] = &[
    "上车",
    "上车！",
    "【上车】",
    "小助在吗",
    "HELPER 你好",
    "这首歌叫什么？",
    "哈哈哈哈哈",
    "有坏词的话",
    "",
    "  ",
    "嗯",
    "66666",
    "😀",
    "主播好",
    "晚上好呀～",
    "ＧＧ",
];
const NAMES: &[&str] = &["甲", "乙***", "丙", "坏名人", "丁", ""];
const GIFTS: &[&str] = &["小花", "火箭", "免费棒"];

/// 随机的直播间。`fast` 时事件挤在一起来（量上限用），否则照真实直播间的样子稀一些。
struct World {
    rng: Rng,
    fast: bool,
    serial: u64,
}

impl World {
    fn user(&mut self) -> User {
        let id = if self.rng.chance(30) {
            0
        } else {
            self.rng.range(1, if self.fast { 2_000 } else { 40 })
        };
        let name = (*self.rng.pick(NAMES)).to_string();
        User::new(id, name)
    }

    fn text(&mut self) -> String {
        let base = (*self.rng.pick(TEXTS)).to_string();
        if self.rng.chance(if self.fast { 70 } else { 30 }) {
            self.serial += 1;
            format!("{base}{}", self.serial)
        } else {
            base
        }
    }

    fn chat(&mut self) -> Chat {
        let badge = self.rng.chance(30).then(|| Badge {
            name: "牌子".into(),
            level: u32::try_from(self.rng.range(1, 30)).unwrap_or(1),
            this_room: self.rng.chance(70),
        });
        let member = self.rng.chance(10).then_some(MemberTier::Captain);
        Chat {
            user: self.user(),
            text: self.text(),
            emoticon: self.rng.chance(5),
            badge,
            member,
            is_streamer: self.rng.chance(4),
            is_moderator: self.rng.chance(3),
            time_ms: 0,
        }
    }

    fn gift(&mut self) -> Gift {
        let name = (*self.rng.pick(GIFTS)).to_string();
        let count = u32::try_from(self.rng.range(1, 10)).unwrap_or(1);
        let each = if name == "免费棒" {
            0
        } else {
            *self.rng.pick(&[100u64, 100, 500, 1_000, 5_000])
        };
        Gift {
            user: self.user(),
            name,
            count,
            total: Yuan::from_milli(each * u64::from(count)),
            paid: each > 0,
            combo_id: None,
        }
    }

    fn event(&mut self) -> Event {
        match self.rng.range(0, 99) {
            65..=79 => Event::Gift(self.gift()),
            80..=82 => Event::SuperChat(SuperChat {
                user: self.user(),
                text: self.text(),
                price: Yuan::from_yuan(self.rng.range(30, 2_000)),
                id: self.rng.next(),
            }),
            83..=84 => Event::Membership(Membership {
                user: self.user(),
                tier: MemberTier::Captain,
                months: 1,
                price: Yuan::from_yuan(138),
            }),
            85..=89 => Event::Enter(self.user()),
            90 => Event::Follow(self.user()),
            91 => Event::Share(self.user()),
            92..=95 => Event::Count {
                kind: CountKind::OnlineRank,
                value: self.rng.range(0, 9_999),
            },
            96 => Event::Connection(Connection::Connected {
                room_id: 1,
                live: None,
            }),
            97 => Event::LiveStart,
            98 => Event::LiveEnd,
            _ => Event::Chat(self.chat()),
        }
    }

    fn gap(&mut self) -> u64 {
        if self.fast {
            self.rng.range(0, 3)
        } else if self.rng.chance(30) {
            0
        } else {
            self.rng.range(0, 1_500)
        }
    }
}

/// 每个种子换一份预算，规则不只在默认值上对。
/// `crowded` 的那一组（挤着来、量上限用）礼物的合并窗口照施工 LV-48 以前的 5 秒、最长 10 秒：窗口长，礼物表才挤得满，
/// 「满了提前结束」那条规则才测得到；出厂的窗口（3 秒、8 秒）在稀的那一组里测。
fn config(rng: &mut Rng, crowded: bool) -> Config {
    let mut c = Config {
        names: vec!["小助".into(), "helper".into()],
        banned: vec!["坏词".into(), "坏名".into(), String::new()],
        ..Config::default()
    };
    c.plain = Budget {
        per_minute: *rng.pick(&[5, 20, 40, 7]),
        burst: *rng.pick(&[1, 5, 10]),
    };
    c.named = Budget {
        per_minute: *rng.pick(&[3, 10, 13]),
        burst: *rng.pick(&[1, 3]),
    };
    c.pool_size = *rng.pick(&[0, 3, 8]);
    if crowded {
        c.gift_window = 5_000;
        c.gift_window_max = 10_000;
    }
    c
}

/// 生成 `count` 个事件，喂给筛子，最后交 `Tick` 直到没有要等的。每一次 `handle` 以后检查 `deadline()` 和上限。
fn simulate(seed: u64, count: usize, fast: bool) -> (Sieve, Record) {
    let mut world = World {
        rng: Rng::new(seed),
        fast,
        serial: 0,
    };
    let mut sieve = Sieve::new(config(&mut world.rng, fast));
    sieve.trace(true);
    let mut record = Record {
        events: Vec::new(),
        outputs: Vec::new(),
    };
    let mut now = 1_000_000;
    let step = |sieve: &mut Sieve, at: u64, input: Input, record: &mut Record| {
        for out in sieve.handle(at, input) {
            record.outputs.push((at, out));
        }
        if let Some(due) = sieve.deadline() {
            assert!(due > at, "seed {seed}: deadline {due} 不晚于 {at}");
        }
        let h = sieve.held();
        assert!(
            h.echoes <= ECHO_MAX && h.echo_ids <= ECHO_MAX * ECHO_IDS_MAX,
            "seed {seed}: {h:?}"
        );
        assert!(
            h.gifts <= GIFTS_MAX && h.pool <= POOL_MAX,
            "seed {seed}: {h:?}"
        );
        assert!(
            h.donors <= DONORS_MAX && h.dropped <= TRACE_MAX,
            "seed {seed}: {h:?}"
        );
        assert!(h.pool <= sieve.config().pool_size, "seed {seed}: {h:?}");
    };
    for _ in 0..count {
        now += world.gap();
        while let Some(due) = sieve.deadline().filter(|due| *due <= now) {
            step(&mut sieve, due, Input::Tick, &mut record);
        }
        let event = world.event();
        record.events.push((now, event.clone()));
        step(&mut sieve, now, Input::Event(event), &mut record);
    }
    let mut ticks = 0;
    while let Some(due) = sieve.deadline() {
        step(&mut sieve, due, Input::Tick, &mut record);
        ticks += 1;
        assert!(ticks < 100_000, "seed {seed}: 一直有到点的事");
    }
    (sieve, record)
}

#[test]
fn random_streams_keep_paid_budget_and_streamer_promises() {
    let (mut lines, mut paid, mut streamer, mut pooled) = (0, 0, 0, 0);
    for seed in 0..300 {
        let (sieve, record) = simulate(seed, 1_000, false);
        let config = sieve.config();
        let mut problems = check_money(&record, config);
        problems.extend(check_budget(&record, config));
        problems.extend(check_streamer(&record));
        assert!(problems.is_empty(), "seed {seed}: {problems:?}");
        let s = sieve.stats();
        lines += s.out_plain + s.out_named;
        paid += s.out_paid;
        streamer += record
            .events
            .iter()
            .filter(|(_, e)| matches!(e, Event::Chat(c) if c.is_streamer))
            .count();
        pooled += s.pool_full + s.pool_expired;
    }
    // 序列要真的用上了这些规则。
    assert!(lines > 50_000, "lines {lines}");
    assert!(paid > 20_000, "paid {paid}");
    assert!(streamer > 5_000, "streamer {streamer}");
    assert!(pooled > 10_000, "pooled {pooled}");
}

#[test]
fn ten_thousand_crowded_random_events_stay_within_every_limit() {
    for seed in 0..20 {
        let (sieve, record) = simulate(1_000 + seed, 10_000, true);
        let config = sieve.config();
        let mut problems = check_money(&record, config);
        problems.extend(check_budget(&record, config));
        problems.extend(check_streamer(&record));
        assert!(problems.is_empty(), "seed {seed}: {problems:?}");
        let s = sieve.stats();
        // 挤到了上限：刷屏表丢过最旧的，礼物表提前结束过。
        assert!(s.echo_evicted > 0, "seed {seed}: {s:?}");
        assert!(s.gift_flushed > 0, "seed {seed}: {s:?}");
        let h = sieve.held();
        assert_eq!((h.gifts, h.echoes, h.pool, h.donors), (0, 0, 0, 0));
    }
}
