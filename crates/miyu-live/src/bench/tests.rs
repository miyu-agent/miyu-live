//! 后台日志 `decided` 那一条的内容：判成了的有回答和算分的每一项，判不了的有原因；没有弹幕的正文和昵称。关上以后
//! 排的不收。

use std::sync::Arc;

use miyu_chat::Unreadable;
use serde_json::json;

use super::{Bench, Job, Submit, Verdict, decided};
use crate::desk::Inbox;
use crate::eventlog::EventLog;
use crate::judge::{Batch, Referee, Row, Unjudged, Weighed};
use crate::testing::rig;

const YES: &str = r#"{"relevance": 7, "willingness": 7, "social": 7, "timing": 7, "continuity": 7, "should_reply": true, "to_bot": true, "substance": true, "severity": 0, "reason": "在问问题"}"#;

fn weighed(referee: &Referee, named: bool) -> Weighed {
    let row = Row {
        seq: 12,
        sender: "live:u1001".into(),
        named,
        hollow: false,
    };
    referee
        .weigh(&Batch {
            venue: "live:90001",
            rows: &[row],
            turns: &[],
            now: 1_700_000_100_000,
        })
        .unwrap()
}

/// 判成了：序号、条件和加分、回答的每一格、算分的每一项、结论、问了几次、模型、用时。
#[test]
fn a_judged_line_is_logged_with_every_number() {
    let referee = Referee::load().unwrap();
    let weighed = weighed(&referee, true);
    let mut outcome = referee.settle(&weighed, Ok(referee.read(YES).unwrap()));
    outcome.tries = 1;
    outcome.model = Some("p/m".into());
    outcome.millis = 42;
    let line = decided(&Verdict {
        epoch: 0,
        model: None,
        seq: 12,
        conditions: weighed.conditions,
        outcome,
    });
    assert_eq!(line["seq"], 12);
    assert_eq!(
        line["conditions"],
        json!([{"kind": "direct", "bonus": 0.15}])
    );
    assert_eq!(line["speak"], true);
    assert_eq!((&line["tries"], &line["millis"]), (&json!(1), &json!(42)));
    assert_eq!(line["model"], "p/m");
    assert_eq!(
        line["answer"],
        json!({"scores": [7.0, 7.0, 7.0, 7.0, 7.0], "should_reply": true, "to_bot": true,
               "substance": true, "severity": 0, "reason": "在问问题"})
    );
    let score = &line["score"];
    assert!(
        (score["raw"].as_f64().unwrap() - 0.7).abs() < 1e-9,
        "{score}"
    );
    assert!(
        (score["bonus"].as_f64().unwrap() - 0.15).abs() < 1e-9,
        "{score}"
    );
    assert!(
        (score["threshold"].as_f64().unwrap() - 0.8).abs() < 1e-9,
        "{score}"
    );
    for key in ["adjust", "lift", "total"] {
        assert!(score[key].is_number(), "{key}: {score}");
    }
    assert_eq!(score["reply"], true);
    assert!(line.get("unjudged").is_none());
}

/// 判不了：原因的写法；没有回答和算分。
#[test]
fn an_unjudged_line_is_logged_with_the_reason() {
    let referee = Referee::load().unwrap();
    for (why, said) in [
        (Unjudged::Timeout, "timeout"),
        (Unjudged::Refused("no_model".into()), "refused: no_model"),
        (
            Unjudged::Unreadable(Unreadable::NoObject),
            "unreadable: NoObject",
        ),
    ] {
        let weighed = weighed(&referee, false);
        let outcome = referee.settle(&weighed, Err(why));
        let line = decided(&Verdict {
            epoch: 0,
            model: None,
            seq: 12,
            conditions: weighed.conditions,
            outcome,
        });
        assert_eq!(line["unjudged"], said);
        assert_eq!(line["speak"], false);
        assert!(line.get("answer").is_none() && line.get("score").is_none());
    }
}

/// 关上以后排的不收，也不起线程。
#[test]
fn a_closed_bench_takes_nothing() {
    let (_core, client) = rig();
    let referee = Arc::new(Referee::load().unwrap());
    let bench = Bench::new(
        client,
        Arc::clone(&referee),
        "s1".into(),
        Arc::new(Inbox::default()),
        Arc::new(EventLog::new(None)),
        0,
    );
    bench.close();
    let job = Job {
        seq: 12,
        weighed: weighed(&referee, false),
        persona: None,
        model: None,
        effort: None,
    };
    assert_eq!(bench.submit(job), Submit::Rejected);
    assert_eq!(bench.probe().workers(), 0);
}
