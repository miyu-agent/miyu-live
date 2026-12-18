use std::time::Duration;

use super::*;
use crate::event::{Chat, Gift, SuperChat, User, Yuan};

fn chat(n: u64) -> Event {
    Event::Chat(Chat {
        user: User::new(n, format!("观众{n}")),
        text: format!("第{n}条"),
        emoticon: false,
        badge: None,
        member: None,
        is_streamer: false,
        is_moderator: false,
        time_ms: 0,
    })
}

fn gift(paid: bool) -> Event {
    Event::Gift(Gift {
        user: User::new(1001, "观众甲".into()),
        name: "小花".into(),
        count: 1,
        total: if paid {
            Yuan::from_milli(100)
        } else {
            Yuan::default()
        },
        paid,
        combo_id: None,
    })
}

fn sc() -> Event {
    Event::SuperChat(SuperChat {
        user: User::new(1002, "观众乙".into()),
        text: "加油".into(),
        price: Yuan::from_yuan(30),
        id: 7,
    })
}

fn drain(q: &EventQueue) -> Vec<Event> {
    std::iter::from_fn(|| q.pop(Duration::ZERO)).collect()
}

#[test]
fn full_queue_drops_oldest_plain_event() {
    let q = EventQueue::new(3);
    for n in 1..=5 {
        q.push(chat(n));
    }
    assert_eq!(drain(&q), vec![chat(3), chat(4), chat(5)]);
    assert_eq!(q.dropped(), (2, 0));
}

#[test]
fn paid_events_survive_a_flood_of_chats() {
    let q = EventQueue::new(3);
    q.push(sc());
    q.push(gift(true));
    for n in 1..=100 {
        q.push(chat(n));
    }
    let got = drain(&q);
    assert_eq!(got, vec![sc(), gift(true), chat(100)]);
    assert_eq!(q.dropped(), (99, 0));
}

#[test]
fn paid_event_into_full_queue_pushes_out_a_chat() {
    let q = EventQueue::new(2);
    q.push(chat(1));
    q.push(chat(2));
    q.push(gift(true));
    assert_eq!(drain(&q), vec![chat(2), gift(true)]);
}

#[test]
fn free_gift_is_droppable_and_queue_of_only_paid_rejects_plain() {
    let q = EventQueue::new(2);
    q.push(gift(false));
    q.push(sc());
    q.push(sc());
    assert_eq!(q.dropped(), (1, 0), "免费礼物先被挤掉");
    q.push(chat(1));
    assert_eq!(q.dropped(), (2, 0), "全是付费的时候新来的弹幕丢掉");
    assert_eq!(drain(&q), vec![sc(), sc()]);
}

#[test]
fn paid_events_have_a_hard_ceiling() {
    let q = EventQueue::new(2);
    for _ in 0..(2 * KEEP_CEILING_FACTOR + 3) {
        q.push(sc());
    }
    assert_eq!(drain(&q).len(), 2 * KEEP_CEILING_FACTOR);
    assert_eq!(q.dropped(), (0, 3));
}

#[test]
fn pop_waits_and_close_wakes() {
    let q = std::sync::Arc::new(EventQueue::new(4));
    assert_eq!(q.pop(Duration::from_millis(10)), None);
    let q2 = q.clone();
    let t = std::thread::spawn(move || q2.pop(Duration::from_secs(10)));
    std::thread::sleep(Duration::from_millis(50));
    q.push(chat(1));
    assert_eq!(t.join().unwrap(), Some(chat(1)));
    let q3 = q.clone();
    let started = std::time::Instant::now();
    let t = std::thread::spawn(move || q3.pop(Duration::from_secs(10)));
    std::thread::sleep(Duration::from_millis(50));
    q.close();
    assert_eq!(t.join().unwrap(), None);
    assert!(started.elapsed() < Duration::from_secs(5));
}
