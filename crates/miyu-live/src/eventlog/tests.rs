//! 换文件、只留最近三个、一行一条。

use serde_json::{Value, json};

use super::{EventLog, FILE};
use crate::testdir::TempDir;

fn lines(path: &std::path::Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn appends_one_json_line_each() {
    let dir = TempDir::new("eventlog-one");
    let log = EventLog::new(Some(dir.path()));
    log.note(5, "stage", json!({"event": {"kind": "saying"}}));
    log.note(6, "dropped", json!("echo"));
    let got = lines(&dir.path().join(FILE));
    assert_eq!(
        got,
        [
            json!({"at": 5, "kind": "stage", "event": {"kind": "saying"}}),
            json!({"at": 6, "kind": "dropped", "value": "echo"}),
        ]
    );
    assert_eq!(log.path(), Some(dir.path().join(FILE).as_path()));
}

/// 到了上限换一个文件；连现在的留三个，最旧的被盖掉；重开时接着数已经写了多少。
#[test]
fn rotates_at_the_limit_and_keeps_three() {
    let dir = TempDir::new("eventlog-rotate");
    let log = EventLog::with_limit(Some(dir.path()), 100);
    for n in 0..20 {
        log.note(
            n,
            "x",
            json!({"pad": "0123456789012345678901234567890123456789"}),
        );
    }
    let main = dir.path().join(FILE);
    let one = dir.path().join(format!("{FILE}.1"));
    let two = dir.path().join(format!("{FILE}.2"));
    assert!(main.exists() && one.exists() && two.exists());
    assert!(!dir.path().join(format!("{FILE}.3")).exists());
    for path in [&main, &one, &two] {
        assert!(std::fs::metadata(path).unwrap().len() <= 100, "{path:?}");
    }
    let newest = lines(&main);
    assert_eq!(newest.last().unwrap()["at"], 19);
    let older = lines(&one);
    assert_eq!(
        older.last().unwrap()["at"].as_u64().unwrap() + 1,
        newest[0]["at"].as_u64().unwrap()
    );
    let reopened = EventLog::with_limit(Some(dir.path()), 100);
    let before = std::fs::metadata(&main).unwrap().len();
    reopened.note(
        99,
        "x",
        json!({"pad": "0123456789012345678901234567890123456789"}),
    );
    let after = std::fs::metadata(&main).unwrap().len();
    assert!(after < before || after <= 100, "{before} -> {after}");
}

#[test]
fn without_a_folder_nothing_is_written() {
    let log = EventLog::new(None);
    log.note(1, "x", Value::Null);
    assert_eq!(log.path(), None);
}
