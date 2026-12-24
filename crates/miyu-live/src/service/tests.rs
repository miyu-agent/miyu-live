//! 登记的工具和方法对着假核心：工具的规格和结果、命令行的方法、字幕事件、状态；凭据不出现在状态、报错、日志里。

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use miyu_ext::{Extension, FakeCore};
use serde_json::{Map, Value, json};

use super::Service;
use crate::clock::SystemClock;
use crate::testdir::TempDir;
use crate::testing::{FakePassport, FakeRoom, FakeVault, fake_credentials};
use crate::words;

struct Rig {
    core: FakeCore,
    service: Arc<Service>,
    room: FakeRoom,
    passport: Arc<FakePassport>,
    dir: TempDir,
    /// 服务处理完了几次推来的配置：开发包照先后一个个调 `on_config` 登记的处理，这一个登记在服务的后面。
    pushes: Arc<AtomicUsize>,
}

impl Rig {
    /// 推一次改了的配置（`extension.config` 的 `keys`），等服务处理完（最多 5 秒）。
    fn push(&self, keys: &Value) {
        let before = self.pushes.load(Ordering::SeqCst);
        self.core
            .notify("extension.config", json!({ "keys": keys }));
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.pushes.load(Ordering::SeqCst) == before {
            assert!(Instant::now() < deadline, "the push was not handled");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

fn rig(name: &str, config: Value, stored: bool) -> Rig {
    let dir = TempDir::new(name);
    // 找回的会话 `s1` 里记着现在这一版的说明（施工 LV-39）：这些测试不看补记。
    crate::intro::record(Some(dir.path()), "s1", false);
    // 也照「没选」设过对话模型（施工 LV-65），同样不看它；`service/tests/model.rs` 自己换掉这一份。
    let matched = json!({"s1": {"model": null}});
    std::fs::write(dir.path().join(crate::model::FILE), matched.to_string()).unwrap();
    // 上下文上限也算设过（施工 LV-74），在 `cap/tests.rs`、`stage/tests/cap.rs` 里看。
    let capped = json!({"s1": crate::cap::CONTEXT});
    std::fs::write(dir.path().join(crate::cap::FILE), capped.to_string()).unwrap();
    let room = FakeRoom::default();
    let passport = Arc::new(FakePassport::default());
    let vault = Arc::new(FakeVault::default());
    if stored {
        *vault.0.lock().unwrap() = Some(fake_credentials());
    }
    let service = Service::new(
        Some(dir.path()),
        Arc::new(room.clone()),
        Arc::clone(&passport) as Arc<dyn crate::login::Passport>,
        vault,
        Arc::new(SystemClock::default()),
        false,
    );
    let mut ext = Extension::new("t", "0");
    // 这些测试看方法自己：不起自动开的线程（自动开在 `auto.rs` 里测，施工 LV-40）。
    service.handlers(&mut ext);
    let pushes = Arc::new(AtomicUsize::new(0));
    let handled = Arc::clone(&pushes);
    ext.on_config(move |_, _| {
        handled.fetch_add(1, Ordering::SeqCst);
    });
    let config: Map<String, Value> = match config {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    let core = FakeCore::start(ext, config);
    core.answer("venue.session", |_| {
        Ok(json!({"session": "s1", "created": false}))
    });
    core.answer("venue.plugins", |_| Ok(json!({})));
    core.answer("session.set_meta", |_| Ok(json!({})));
    crate::testing::plain_engine(&core);
    Rig {
        core,
        service,
        room,
        passport,
        dir,
        pushes,
    }
}

fn method(core: &FakeCore, name: &str, params: Value) -> Value {
    let mut call = json!({"method": name, "language": "zh"});
    call["params"] = params;
    core.request("method.call", call)
}

/// `live_login`：说明照施工单、没有参数、只在本机会话里给、不是场所插件；结果是 JSON，只有约定的几个字段。
#[test]
fn the_login_tool_is_local_only_and_answers_json() {
    let rig = rig("svc-tool", json!({}), false);
    let tool = rig
        .core
        .tools()
        .into_iter()
        .find(|tool| tool["name"] == "live_login")
        .unwrap();
    assert_eq!(tool["description"], words::LOGIN_TOOL);
    assert_eq!(
        tool["input_schema"],
        json!({"type": "object", "properties": {}})
    );
    assert_eq!(tool["venues"], json!(["local"]));
    assert!(tool.get("plugin").is_none());
    let result = rig.core.call_tool("live_login", json!({}));
    let text = result["blocks"][0]["text"].as_str().unwrap();
    let answer: Value = serde_json::from_str(text).unwrap();
    let image = rig.dir.path().join(crate::login::QR_FILE);
    assert_eq!(
        answer,
        json!({"status": "pending", "qr_image": image.to_string_lossy(), "expires_in": 180})
    );
    let again: Value = serde_json::from_str(
        rig.core.call_tool("live_login", json!({}))["blocks"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(again["status"], "waiting");
}

/// 命令行的 `login`：同一个状态，另带给人看的字和二维码的字符画。
#[test]
fn the_login_method_adds_text_and_the_qr_art() {
    let rig = rig("svc-login", json!({}), false);
    let got = method(&rig.core, "login", json!({}));
    assert_eq!(got["status"], "pending");
    assert!(
        got["text"][0]
            .as_str()
            .unwrap()
            .starts_with("请用直播平台的手机客户端扫这个二维码")
    );
    let art = got["art"].as_str().unwrap();
    assert!(art.lines().count() > 10 && art.contains('█'));
    assert_eq!(method(&rig.core, "login", json!({}))["status"], "waiting");
    let out = method(&rig.core, "logout", json!({}));
    assert_eq!(out["text"][0], "退出登录了。");
}

/// `stage.event` 收下就回，事件进日志、字幕文件。
#[test]
fn stage_events_are_taken_at_once() {
    let rig = rig("svc-stage", json!({}), false);
    let began = Instant::now();
    let got = method(
        &rig.core,
        "stage.event",
        json!({"events": [{"kind": "saying", "round": 1, "id": 3, "text": "欢迎来到直播间", "duration_ms": 1200, "at": 1}]}),
    );
    assert_eq!(got, json!({}));
    assert!(began.elapsed() < Duration::from_secs(2));
    let ai = rig.dir.path().join(crate::subtitles::AI_FILE);
    let deadline = Instant::now() + Duration::from_secs(5);
    while std::fs::read_to_string(&ai).unwrap_or_default() != "欢迎来到直播间" {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    let log = std::fs::read_to_string(rig.dir.path().join(crate::eventlog::FILE)).unwrap();
    assert!(log.contains("欢迎来到直播间"));
}

/// `on` 不成的原因照语言说清；不是数字的直播间号先被拒。
#[test]
fn on_refusals_are_explained() {
    let rig = rig("svc-on-errors", json!({}), false);
    let no_room = method(&rig.core, "on", json!({}));
    assert_eq!(no_room["error"]["data"]["code"], "no_room", "{no_room}");
    assert!(
        no_room["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("直播间号没有填")
    );
    let bad = method(&rig.core, "on", json!({"room": "abc"}));
    assert_eq!(bad["error"]["data"]["code"], "bad_params");
    rig.core.answer("bus.call", |_| {
        Err(json!({"code": -32010, "message": "none", "data": {"reason": "no_provider"}}))
    });
    let engine = method(&rig.core, "on", json!({"room": "90001"}));
    assert_eq!(engine["error"]["data"]["code"], "no_engine");
    assert!(
        engine["error"]["message"]
            .as_str()
            .unwrap()
            .contains("对话引擎")
    );
}

/// 开着的状态：直播间、会话、登录了谁、字幕和日志的路径；凭据（假的）不出现在状态、日志、报错里。
#[test]
fn status_shows_the_login_but_never_the_credentials() {
    let rig = rig("svc-status", json!({"live.room": "90001"}), true);
    *rig.passport.valid.lock().unwrap() = Some(42);
    let on = method(&rig.core, "on", json!({}));
    assert_eq!(on["room"], 90001, "{on}");
    assert_eq!(*rig.room.opened.lock().unwrap(), [(90001, true)]);
    let status = method(&rig.core, "status", json!({}));
    assert_eq!(status["on"], true);
    assert_eq!(status["login"], "logged_in");
    assert_eq!(status["user"], "样本主播");
    assert_eq!(status["session"], "s1");
    let text: Vec<&str> = status["text"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(text.contains(&"登录了：样本主播"), "{text:?}");
    assert!(text.iter().any(|line| line.contains("subtitle-ai.txt")));
    assert!(text.iter().any(|line| line.contains("subtitle-heard.txt")));
    assert!(text.iter().any(|line| line.contains("events.jsonl")));
    // 沙盒默认关（施工 LV-41 己）。
    assert!(
        text.iter().any(|line| line.starts_with("沙盒：关着。")),
        "{text:?}"
    );
    assert_eq!(status["sandbox"], false);
    assert!(
        text.iter().any(|line| line.starts_with("连接交来：弹幕 0")),
        "{text:?}"
    );
    assert!(text.iter().any(|line| line.starts_with("给 AI 看的行：")));
    assert!(text.iter().any(|line| line.starts_with("筛子丢掉：")));
    assert_eq!(status["traffic"]["in"]["chats"], 0);
    rig.core.answer("bus.call", |_| {
        Err(json!({"code": -32010, "message": "none", "data": {"reason": "no_provider"}}))
    });
    let refused = method(&rig.core, "on", json!({"room": 90002}));
    assert!(refused.get("error").is_some());
    let off = method(&rig.core, "off", json!({}));
    let log =
        std::fs::read_to_string(rig.dir.path().join(crate::eventlog::FILE)).unwrap_or_default();
    let everything = format!("{on}{status}{refused}{off}{log}");
    assert!(!everything.contains("FAKE-"), "{everything}");
}

/// 存着的凭据失效了：不带凭据连，状态写明看不到名字。没有凭据：匿名，状态写明。
#[test]
fn stale_or_missing_credentials_connect_anonymously() {
    let stale = rig("svc-stale", json!({}), true);
    method(&stale.core, "on", json!({"room": 90001}));
    assert_eq!(*stale.room.opened.lock().unwrap(), [(90001, false)]);
    let status = method(&stale.core, "status", json!({}));
    assert_eq!(status["login"], "rejected");
    method(&stale.core, "off", json!({}));
    let anon = rig("svc-anon", json!({}), false);
    method(&anon.core, "on", json!({"room": 90001}));
    let status = method(&anon.core, "status", json!({}));
    assert_eq!(status["login"], "anonymous");
    assert!(
        status["text"]
            .as_array()
            .unwrap()
            .iter()
            .any(|line| line == "没有登录，看不到观众的名字")
    );
    method(&anon.core, "off", json!({}));
}

/// 真的凭据文件：扫码成功写进状态目录，重开的服务（等于程序重启）认得是已经登录；坏文件当没登录、`status` 写明，
/// 文件的内容不进 `status`、日志、报错；退出登录删掉文件。
#[test]
fn the_credentials_file_round_trip() {
    let dir = TempDir::new("svc-vault");
    let file = dir.path().join(crate::accounts::FILE);
    let start = |passport: &Arc<FakePassport>| {
        let service = Service::new(
            Some(dir.path()),
            Arc::new(FakeRoom::default()),
            Arc::clone(passport) as Arc<dyn crate::login::Passport>,
            Arc::new(crate::accounts::FileVault::new(Some(dir.path()))),
            Arc::new(SystemClock::default()),
            false,
        );
        let mut ext = Extension::new("t", "0");
        service.register(&mut ext);
        FakeCore::start(ext, Map::new())
    };
    let passport = Arc::new(FakePassport::default());
    *passport.valid.lock().unwrap() = Some(42);
    let core = start(&passport);
    assert_eq!(method(&core, "login", json!({}))["status"], "pending");
    passport
        .polls
        .lock()
        .unwrap()
        .push_back(Ok(
            live_bili::login::PollStatus::Success(fake_credentials()),
        ));
    assert_eq!(method(&core, "login", json!({}))["status"], "success");
    assert!(file.exists());
    drop(core);
    let core = start(&passport);
    assert_eq!(
        method(&core, "login", json!({}))["status"],
        "already_logged_in"
    );
    std::fs::write(&file, "FAKE-BROKEN-CONTENT").unwrap();
    assert_eq!(method(&core, "login", json!({}))["status"], "pending");
    let status = method(&core, "status", json!({}));
    assert_eq!(status["credentials"], "unreadable");
    assert!(
        status["text"]
            .as_array()
            .unwrap()
            .iter()
            .any(|line| line.as_str().unwrap().starts_with("登录凭据文件读不出"))
    );
    let out = method(&core, "logout", json!({}));
    assert_eq!(out["text"][0], "退出登录了。");
    assert!(!file.exists());
    assert_eq!(
        method(&core, "logout", json!({}))["text"][0],
        "退出登录了。"
    );
    let log = std::fs::read_to_string(dir.path().join(crate::eventlog::FILE)).unwrap_or_default();
    let everything = format!("{status}{out}{log}");
    assert!(!everything.contains("FAKE-"), "{everything}");
}

/// 关着的时候，沙盒那一行照现在的配置（下一次 `on` 用它）。
#[test]
fn status_tells_the_configured_sandbox_when_off() {
    let rig = rig("svc-sandbox", json!({"live.session.sandbox": false}), false);
    let status = method(&rig.core, "status", json!({}));
    assert_eq!(status["on"], false);
    assert_eq!(status["sandbox"], false);
    assert!(
        status["text"]
            .as_array()
            .unwrap()
            .iter()
            .any(|line| line.as_str().unwrap().starts_with("沙盒：关着。"))
    );
}

/// 禁词（施工 LV-15）：`withheld` 记进日志、`status` 的「没念的句子」加一；字幕文件不动；词表里的词不出现在
/// `status`、日志、报错里（超长的那一条只说是第几个）。
#[test]
fn withheld_is_counted_and_the_banned_words_never_show() {
    const WORD: &str = "FAKE-BANNED-WORD";
    let rig = rig(
        "svc-banned",
        json!({"live.room": "90001", "live.chat.banned": [WORD, "  "]}),
        false,
    );
    rig.core
        .answer("bus.call", |params| match params["method"].as_str() {
            Some("status") => Ok(json!({"banned": 1, "plain_after_ms": 0})),
            _ => Ok(json!({"plugins": [], "names": []})),
        });
    let on = method(&rig.core, "on", json!({"now": true}));
    assert_eq!(on["room"], 90001, "{on}");
    let scene = rig
        .core
        .received()
        .into_iter()
        .find(|line| line["params"]["method"] == "scene")
        .unwrap();
    assert_eq!(scene["params"]["params"]["banned"], json!([WORD]));
    let got = method(
        &rig.core,
        "stage.event",
        json!({"events": [{"kind": "withheld", "round": 1, "id": 2, "at": 5}]}),
    );
    assert_eq!(got, json!({}));
    let status = method(&rig.core, "status", json!({}));
    assert_eq!(status["traffic"]["withheld"], 1);
    assert!(status["text"].as_array().unwrap().iter().any(|line| {
        line.as_str()
            .unwrap()
            .ends_with("没念的句子 1；等太久没轮到回答的 0 条")
    }));
    let log_path = rig.dir.path().join(crate::eventlog::FILE);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !std::fs::read_to_string(&log_path)
        .unwrap_or_default()
        .contains("withheld")
    {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let ai = std::fs::read_to_string(rig.dir.path().join(crate::subtitles::AI_FILE)).unwrap();
    assert_eq!(ai, "", "subtitles are not touched");
    method(&rig.core, "off", json!({}));
    rig.core.answer("venue.session", |_| {
        Ok(json!({"session": "s1", "created": false}))
    });
    let too_long = format!("{WORD}{}", "x".repeat(64));
    let refused = {
        let core = &rig.core;
        core.notify(
            "extension.config",
            json!({"keys": {"live.chat.banned": [WORD, too_long]}}),
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
        method(core, "on", json!({"now": true}))
    };
    assert_eq!(
        refused["error"]["data"]["code"], "banned_too_long",
        "{refused}"
    );
    assert!(
        refused["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("第 2 个禁词超过 64 个字")
    );
    let written = std::fs::read_to_string(&log_path).unwrap_or_default();
    let everything = format!("{on}{status}{refused}{written}");
    assert!(!everything.contains(WORD), "{everything}");
}

mod air;
mod auto;
mod budget;
mod bus;
mod captions;
mod cleared;
mod judge_model;
mod look;
mod model;
mod off;
mod removed;
mod reopen;
mod reply;
mod sandbox;
mod title;
