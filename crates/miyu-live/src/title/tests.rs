//! 直播间会话的标题（施工 LV-40 补），对着假核心开直播（`Stage::on`）：新造的起一次、再开不再起；找回的没记过的补一次；
//! 被拒的照样开、不记、下一次再试；没有状态目录时找回的不起。假核心握手的语言是英文，这里的标题是英文那一句；中文的
//! 那一句经方法调用的语言挑，在 `service/tests/title.rs`。

use std::path::Path;
use std::sync::Arc;

use miyu_ext::FakeCore;
use serde_json::{Value, json};

use super::{FILE, done};
use crate::clock::SystemClock;
use crate::eventlog::EventLog;
use crate::settings::Settings;
use crate::stage::Stage;
use crate::testdir::TempDir;
use crate::testing::{FakeRoom, calls, rig};

fn stage(state: Option<&Path>) -> Stage {
    Stage::new(
        Arc::new(FakeRoom::default()),
        Arc::new(EventLog::new(state)),
        Arc::new(SystemClock::default()),
    )
}

/// 假核心收到的 `session.set_meta` 的参数。
fn titles(core: &FakeCore) -> Vec<Value> {
    calls(core)
        .into_iter()
        .filter(|(method, _)| method == "session.set_meta")
        .map(|(_, params)| params)
        .collect()
}

fn found(core: &FakeCore) {
    core.answer("venue.session", |_| {
        Ok(json!({"session": "s1", "created": false}))
    });
}

/// 开一次再关掉（关掉以后再开才会重新造、找回会话）。
fn on_off(stage: &Stage, client: &miyu_ext::Core) {
    stage
        .on(client, Some(90001), &Settings::default(), None)
        .unwrap();
    assert!(stage.snapshot().is_some());
    stage.off(client);
}

/// 新造的会话：调一次 `session.set_meta`，标题是「直播间 90001」的英文那一句，记进 `titled.json`；再开（找回的）不再调。
#[test]
fn a_new_session_gets_the_title_once() {
    let (core, client) = rig();
    let dir = TempDir::new("title-new");
    let stage = stage(Some(dir.path()));
    on_off(&stage, &client);
    assert_eq!(
        titles(&core),
        [json!({"session": "s1", "title": "Live room 90001"})]
    );
    assert!(done(Some(dir.path()), "s1"));
    found(&core);
    on_off(&stage, &client);
    on_off(&stage, &client);
    assert_eq!(titles(&core).len(), 1);
}

/// 找回的会话（以前的程序造的、这里没有记过）：补起一次；再开不再起。`intro.json` 照旧是会话对指纹（带着 `keep` 记的
/// 后面跟 `keep`，施工 LV-74）。
#[test]
fn a_found_session_without_a_record_gets_it_once() {
    let (core, client) = rig();
    found(&core);
    let dir = TempDir::new("title-found");
    let stage = stage(Some(dir.path()));
    on_off(&stage, &client);
    assert_eq!(titles(&core).len(), 1);
    on_off(&stage, &client);
    assert_eq!(titles(&core).len(), 1);
    let intro: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.path().join(crate::intro::FILE)).unwrap(),
    )
    .unwrap();
    assert_eq!(
        intro,
        json!({"s1": format!("{} keep", crate::intro::mark())})
    );
    let titled: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join(FILE)).unwrap()).unwrap();
    assert_eq!(titled, json!({"s1": true}));
}

/// `session.set_meta` 被拒（能力没批）：照样开成，后台日志记一条 `core`，没有记成起过；下一次开再试，成了才记。
#[test]
fn a_refused_title_does_not_stop_the_live_and_is_tried_again() {
    let (core, client) = rig();
    core.answer("session.set_meta", |_| {
        Err(json!({"code": -32010, "message": "no", "data": {"reason": "needs_approval"}}))
    });
    let dir = TempDir::new("title-refused");
    let stage = stage(Some(dir.path()));
    on_off(&stage, &client);
    assert_eq!(titles(&core).len(), 1);
    assert!(!done(Some(dir.path()), "s1"));
    let log = std::fs::read_to_string(dir.path().join(crate::eventlog::FILE)).unwrap();
    let refused: Vec<Value> = log
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["kind"] == "core")
        .collect();
    assert_eq!(refused.len(), 1, "{log}");
    assert_eq!(
        (refused[0]["method"].clone(), refused[0]["code"].clone()),
        (json!("session.set_meta"), json!("needs_approval"))
    );
    found(&core);
    core.answer("session.set_meta", |_| Ok(json!({})));
    on_off(&stage, &client);
    assert_eq!(titles(&core).len(), 2);
    assert!(done(Some(dir.path()), "s1"));
    on_off(&stage, &client);
    assert_eq!(titles(&core).len(), 2);
}

/// 没有状态目录：找回的不起（记不了，不能每次都起），新造的起。
#[test]
fn without_a_state_dir_only_new_sessions_get_a_title() {
    let (core, client) = rig();
    found(&core);
    let stage = stage(None);
    on_off(&stage, &client);
    assert!(titles(&core).is_empty());
    let (core, client) = rig();
    on_off(&self::stage(None), &client);
    assert_eq!(titles(&core).len(), 1);
}
