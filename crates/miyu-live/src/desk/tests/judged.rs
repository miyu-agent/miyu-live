//! 要判的行（施工 LV-35 验收第 2 条）：由模型判断时问判官（用途、旁路、`effort` 照 LV-31），判官回要接的才告诉引擎、
//! 参数和以前一样；点名的照规矩直接接或者先判；判官超时、报错时点名的接、别的不接；都接的不问；付费的、主播的不等；
//! 引擎回 `busy` 的不重发、记数；每判一次记一条 `decided`，里面没有弹幕的正文和昵称。

use std::time::Duration;

use serde_json::json;

use super::court::{NO, court, named, plain, wait_for};
use crate::judge::Referee;
use crate::lines::{Entry, Kind};
use crate::reply::{Judge, Rules};

/// 由模型判断，思考程度是清单的出厂值 `off`（真核心交来的配置里有它）。
fn model() -> Rules {
    Rules {
        effort: Some("off".to_string()),
        ..Rules::default()
    }
}

/// 由模型判断：普通弹幕记进会话以后问判官，`model.call` 的用途、旁路、会话、`effort` 照 LV-31，人格照规矩带；回要接的
/// 告诉引擎（参数和以前一样），回不接的不告诉。流量记判了两次、要接一次；后台日志各记一条 `decided`。
#[test]
fn the_judge_decides_which_plain_lines_are_written() {
    let court = court("desk-judged-model", model(), Referee::load().unwrap());
    court.script.answers.lock().unwrap().insert(11, Ok(NO));
    court.push(plain(1001, "今天唱什么歌？"));
    court.push(plain(1002, "哈哈哈哈"));
    wait_for("two verdicts", || court.judged() == 2);
    assert_eq!(
        court.writes(),
        [
            json!({"seq": 10, "from": "样本观众1001", "text": "今天唱什么歌？", "kind": "plain",
                   "msg": "1700000000000-1", "external": "live:u1001"})
        ]
    );
    let asked = court.sent("model.call");
    assert_eq!(asked.len(), 2);
    for params in &asked {
        assert_eq!(params["purpose"], "live-judge");
        assert_eq!(params["side"], "judge");
        assert_eq!(params["session"], "s1");
        assert_eq!(params["effort"], "off");
        assert_eq!(params["messages"].as_array().unwrap().len(), 2);
    }
    assert_eq!(
        court.sent("persona.read"),
        [
            json!({"persona": "p1", "prompt": "persona"}),
            json!({"persona": "p1", "prompt": "persona"})
        ]
    );
    let replies = court.watch.lock().unwrap().replies;
    assert_eq!((replies.judged, replies.accepted, replies.busy), (2, 1, 0));
    // 假核心收到 `conversation.write` 在前、记行的那一头记数在后（它等回答回来才记）：等记数跟上。
    wait_for("the tally", || court.tally.lock().unwrap().written == 1);
    let decided = court.decided();
    assert_eq!(decided.len(), 2, "{decided:?}");
    let first = decided.iter().find(|line| line["seq"] == 10).unwrap();
    assert_eq!(first["speak"], true);
    assert_eq!(first["conditions"][0]["kind"], "sampled");
    assert_eq!(first["answer"]["scores"], json!([7.0, 7.0, 7.0, 7.0, 7.0]));
    assert_eq!(first["answer"]["reason"], "观众在问问题");
    assert_eq!(first["model"], "p/m");
    for key in ["raw", "adjust", "bonus", "lift", "threshold", "total"] {
        assert!(first["score"][key].is_number(), "{key}: {first}");
    }
    let second = decided.iter().find(|line| line["seq"] == 11).unwrap();
    assert_eq!(second["speak"], false);
    for line in &decided {
        let text = line.to_string();
        for private in ["今天唱什么歌", "哈哈哈哈", "样本观众"] {
            assert!(!text.contains(private), "{text}");
        }
    }
}

/// 不带人格的规矩：不读人格。
#[test]
fn the_persona_is_left_out_by_the_rules() {
    let rules = Rules {
        persona: false,
        ..model()
    };
    let court = court("desk-judged-nopersona", rules, Referee::load().unwrap());
    court.push(plain(1001, "主播好"));
    wait_for("the write", || court.written() == [10]);
    assert!(court.sent("persona.read").is_empty());
    assert_eq!(court.sent("model.call").len(), 1);
}

/// 摘要（`live:audience`）和没有编号的观众（`live:anon`）的弹幕也照样问判官，判官说接以后告诉引擎。
#[test]
fn digests_and_anonymous_lines_are_judged_too() {
    let court = court("desk-judged-digest", model(), Referee::load().unwrap());
    court.push(Entry {
        external: "live:audience".into(),
        name: "audience".into(),
        ..plain(0, "(6 people said: 来了)")
    });
    court.push(Entry {
        external: "live:anon".into(),
        name: String::new(),
        ..plain(0, "你好")
    });
    wait_for("two writes", || court.written() == [10, 11]);
    assert_eq!(court.sent("model.call").len(), 2);
    assert!(
        court
            .decided()
            .iter()
            .all(|line| line.get("unjudged").is_none())
    );
}

/// 点名的（施工 LV-49 甲）：默认的规矩点名的也先问判官；关掉以后不问、直接告诉引擎。
#[test]
fn named_lines_follow_the_rules() {
    let asking = court("desk-judged-named-on", model(), Referee::load().unwrap());
    asking.script.answers.lock().unwrap().insert(10, Ok(NO));
    asking.push(named(1001, "小助手你好"));
    wait_for("the verdict", || asking.judged() == 1);
    assert_eq!(asking.sent("model.call").len(), 1);
    assert!(asking.writes().is_empty(), "the judge said no");

    let rules = Rules {
        named: false,
        ..model()
    };
    let direct = court("desk-judged-named-off", rules, Referee::load().unwrap());
    direct.push(named(1001, "小助手在吗"));
    wait_for("the write", || direct.written() == [10]);
    assert_eq!(direct.writes()[0]["kind"], "named");
    assert!(direct.sent("model.call").is_empty());
    assert!(direct.sent("venue.records").is_empty());
    assert_eq!(direct.judged(), 0);
}

/// 判官报错（核心拒了 `model.call`）：点名的照接，普通的不接。
#[test]
fn a_refused_judge_lets_only_named_lines_through() {
    let rules = Rules {
        named: true,
        ..model()
    };
    let court = court("desk-judged-refused", rules, Referee::load().unwrap());
    court
        .script
        .answers
        .lock()
        .unwrap()
        .insert(10, Err("no_model"));
    court
        .script
        .answers
        .lock()
        .unwrap()
        .insert(11, Err("no_model"));
    court.push(named(1001, "小助手在吗"));
    court.push(plain(1002, "在吗"));
    wait_for("two verdicts", || court.judged() == 2);
    assert_eq!(court.written(), [10]);
    let decided = court.decided();
    assert!(
        decided
            .iter()
            .all(|line| line["unjudged"] == "refused: no_model"),
        "{decided:?}"
    );
}

/// 判官超时（回答扣着，超过这一次的时限）：点名的照接，普通的不接。
#[test]
fn a_slow_judge_lets_only_named_lines_through() {
    let rules = Rules {
        named: true,
        ..model()
    };
    let referee = Referee::load().unwrap().with_timeouts(150, 200);
    let court = court("desk-judged-timeout", rules, referee);
    court.script.held.lock().unwrap().extend([10, 11]);
    court.push(named(1001, "小助手在吗"));
    court.push(plain(1002, "在吗"));
    wait_for("two verdicts", || court.judged() == 2);
    assert_eq!(court.written(), [10]);
    assert!(
        court
            .decided()
            .iter()
            .all(|line| line["unjudged"] == "timeout")
    );
}

/// 都接：不问判官，普通的、点名的每一条都告诉引擎，照先后。
#[test]
fn answer_all_asks_nobody() {
    let rules = Rules {
        judge: Judge::All,
        ..model()
    };
    let court = court("desk-judged-all", rules, Referee::load().unwrap());
    court.push(plain(1001, "一"));
    court.push(named(1002, "小助手二"));
    court.push(plain(1003, "三"));
    wait_for("three writes", || court.written() == [10, 11, 12]);
    assert!(court.sent("model.call").is_empty());
    assert!(court.sent("venue.records").is_empty());
    assert_eq!(court.judged(), 0);
}

/// 付费的、主播的：前面的普通弹幕还扣在判官那里时，照样马上告诉引擎，不问判官；放开以后普通的才交。
#[test]
fn paid_and_streamer_lines_do_not_wait() {
    let court = court("desk-judged-paid", model(), Referee::load().unwrap());
    court.script.held.lock().unwrap().insert(10);
    court.push(plain(1001, "主播唱首歌吧"));
    court.hold.wait_inside(1, Duration::from_secs(5));
    court.push(Entry {
        kind: Kind::Paid,
        judged: false,
        words: vec!["样本观众1002".into()],
        ..plain(1002, "(gift: 小花花 x1, 5 yuan)")
    });
    court.push(Entry {
        external: "live:owner".into(),
        judged: false,
        ..plain(2001, "欢迎大家")
    });
    wait_for("two direct writes", || court.written() == [11, 12]);
    assert_eq!(court.sent("model.call").len(), 1);
    court.hold.release("10");
    wait_for("the held one", || court.written() == [11, 12, 10]);
}

/// 引擎回 `busy`：这一条不重发、不重交场景，流量里 `busy` 加一，不算告诉引擎失败；后面的照常告诉。
#[test]
fn a_busy_engine_drops_the_line() {
    let rules = Rules {
        judge: Judge::All,
        ..model()
    };
    let court = court("desk-judged-busy", rules, Referee::load().unwrap());
    court.script.busy.lock().unwrap().insert(10);
    court.push(plain(1001, "一"));
    court.push(plain(1002, "二"));
    wait_for("two tries", || court.writes().len() == 2);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(court.written(), [10, 11], "no resend");
    let scenes = court
        .sent("bus.call")
        .iter()
        .filter(|params| params["method"] == "scene")
        .count();
    assert_eq!(scenes, 0);
    assert_eq!(court.watch.lock().unwrap().replies.busy, 1);
    let tally = *court.tally.lock().unwrap();
    assert_eq!((tally.written, tally.write_failed), (1, 0));
}
