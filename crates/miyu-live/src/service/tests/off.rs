//! 直播关着时的 `status` 也说登录了没有（施工 LV-16 甲）：凭据文件读得懂、知道昵称和不知道昵称，没有文件，读不出；
//! 查的时候一个平台调用都不发。直播开着时的输出和改之前逐字一样（样本是改之前的程序交出来的）。

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use live_bili::Credentials;
use live_bili::login::{LoginError, PollStatus, QrLogin};
use miyu_ext::{Extension, FakeCore};
use serde_json::{Map, Value, json};

use super::{Service, method};
use crate::accounts::{FILE, FileVault, encode};
use crate::clock::SystemClock;
use crate::login::Passport;
use crate::testdir::TempDir;
use crate::testing::{FakePassport, FakeRoom, fake_credentials};

/// 数平台调用的假平台（里面是 [`FakePassport`]，`who` 认编号 42、昵称「样本主播」）。
#[derive(Default)]
struct Counted {
    inner: FakePassport,
    calls: AtomicUsize,
}

impl Passport for Counted {
    fn start(&self) -> Result<QrLogin, LoginError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.start()
    }

    fn poll(&self, key: &str) -> Result<PollStatus, LoginError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.poll(key)
    }

    fn who(&self, credentials: &Credentials) -> Result<Option<String>, LoginError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.who(credentials)
    }
}

struct Rig {
    core: FakeCore,
    passport: Arc<Counted>,
    dir: TempDir,
}

/// 真的凭据文件（`file` 是它的内容，`None` 是没有文件）、假直播间、直播间号 90001。
fn rig(name: &str, file: Option<&str>) -> Rig {
    let dir = TempDir::new(name);
    // 找回的会话 `s1` 里记着现在这一版的说明（施工 LV-39）：这些测试不看补记。
    crate::intro::record(Some(dir.path()), "s1", false);
    if let Some(text) = file {
        std::fs::write(dir.path().join(FILE), text).unwrap();
    }
    let passport = Arc::new(Counted::default());
    *passport.inner.valid.lock().unwrap() = Some(42);
    let service = Service::new(
        Some(dir.path()),
        Arc::new(FakeRoom::default()),
        Arc::clone(&passport) as Arc<dyn Passport>,
        Arc::new(FileVault::new(Some(dir.path()))),
        Arc::new(SystemClock::default()),
        false,
    );
    let mut ext = Extension::new("t", "0");
    // 这些测试看 `status` 自己：不起自动开的线程（自动开在 `auto.rs` 里测，施工 LV-40）。
    service.handlers(&mut ext);
    let mut config = Map::new();
    config.insert("live.room".to_string(), json!("90001"));
    let core = FakeCore::start(ext, config);
    core.answer("venue.session", |_| {
        Ok(json!({"session": "s1", "created": false}))
    });
    core.answer("venue.plugins", |_| Ok(json!({})));
    core.answer("session.set_meta", |_| Ok(json!({})));
    crate::testing::plain_engine(&core);
    Rig {
        core,
        passport,
        dir,
    }
}

/// 被 `off` 停住以后的第一行（施工 LV-40）。
const PAUSED: &str = "直播：停着（用 miyu live off 停的，miyu live on 恢复）";

fn calls(rig: &Rig) -> usize {
    rig.passport.calls.load(Ordering::SeqCst)
}

/// 关着时的 `status`：核对没有平台调用、第一行是「关着」（还没试过自己开的那一句，被 `off` 停住的是停着的那一句，
/// 施工 LV-40）、`line` 那一句紧跟在后面并且只出现一次。
fn off_status(rig: &Rig, line: &str) -> Value {
    off_status_after(rig, "直播：关着", line)
}

fn off_status_after(rig: &Rig, first: &str, line: &str) -> Value {
    let before = calls(rig);
    let status = method(&rig.core, "status", json!({}));
    assert_eq!(calls(rig), before, "status sends no platform request");
    assert_eq!(status["on"], false, "{status}");
    let text: Vec<&str> = status["text"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(text.first(), Some(&first), "{text:?}");
    assert_eq!(text.get(1), Some(&line), "{text:?}");
    assert_eq!(text.iter().filter(|said| **said == line).count(), 1);
    assert!(!status.to_string().contains("FAKE-"), "{status}");
    status
}

/// 凭据文件读得懂、内存里已经知道昵称（扫码或者查过一次以后）：「登录了：昵称」。
#[test]
fn off_status_names_the_known_user() {
    let rig = rig("svc-off-named", Some(&encode(&fake_credentials())));
    assert_eq!(
        method(&rig.core, "login", json!({}))["status"],
        "already_logged_in"
    );
    let status = off_status(&rig, "登录了：样本主播");
    assert_eq!(status["login"], "logged_in");
    assert_eq!(status["user"], "样本主播");
}

/// 凭据文件读得懂、还不知道昵称：「还不知道昵称」那一句，不为了昵称去问平台。
#[test]
fn off_status_does_not_ask_for_the_nickname() {
    let rig = rig("svc-off-unknown", Some(&encode(&fake_credentials())));
    let status = off_status(&rig, "登录了（还不知道昵称）");
    assert_eq!(status["login"], "logged_in");
    assert!(status.get("user").is_none(), "{status}");
    assert_eq!(calls(&rig), 0);
}

/// 没有凭据文件：「没有登录」。
#[test]
fn off_status_says_anonymous_without_a_file() {
    let rig = rig("svc-off-anon", None);
    let status = off_status(&rig, "没有登录，看不到观众的名字");
    assert_eq!(status["login"], "anonymous");
    assert!(status.get("credentials").is_none(), "{status}");
}

/// 凭据文件在但是读不出：读不出的那一句只说一次，文件的内容不进输出。
#[test]
fn off_status_says_the_file_is_unreadable() {
    let rig = rig("svc-off-broken", Some("FAKE-BROKEN-CONTENT"));
    let status = off_status(
        &rig,
        "登录凭据文件读不出或者格式不对，当作没有登录；可以运行 miyu live login 重新登录。",
    );
    assert_eq!(status["login"], "unreadable");
    assert_eq!(status["credentials"], "unreadable");
}

/// 开播时查到存着的凭据失效了：关掉以后照样说失效，不说「登录了」；重新扫码成功以后说登录了。
#[test]
fn off_status_says_rejected_until_a_new_login() {
    let rig = rig("svc-off-stale", Some(&encode(&fake_credentials())));
    *rig.passport.inner.valid.lock().unwrap() = None;
    assert_eq!(method(&rig.core, "on", json!({}))["room"], 90001);
    method(&rig.core, "off", json!({}));
    let status = off_status_after(
        &rig,
        PAUSED,
        "登录凭据失效了，照匿名接着连，看不到观众的名字",
    );
    assert_eq!(status["login"], "rejected");
    assert_eq!(method(&rig.core, "login", json!({}))["status"], "pending");
    *rig.passport.inner.valid.lock().unwrap() = Some(42);
    rig.passport
        .inner
        .polls
        .lock()
        .unwrap()
        .push_back(Ok(PollStatus::Success(fake_credentials())));
    assert_eq!(method(&rig.core, "login", json!({}))["status"], "success");
    let status = off_status_after(&rig, PAUSED, "登录了：样本主播");
    assert_eq!(status["login"], "logged_in");
}

/// 把输出里临时目录的路径换成 `<dir>`（每次跑都不同）。
fn normalized(value: Value, dir: &str) -> Value {
    match value {
        // Windows 上目录后面的分隔符是反斜杠：换成斜杠，和记下来的那一份（在 Linux 上跑出来的）比。
        Value::String(text) => {
            Value::String(text.replace(dir, "<dir>").replace("<dir>\\", "<dir>/"))
        }
        Value::Array(items) => {
            Value::Array(items.into_iter().map(|v| normalized(v, dir)).collect())
        }
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, v)| (key, normalized(v, dir)))
                .collect(),
        ),
        other => other,
    }
}

fn on_status(rig: &Rig) -> Value {
    let on = method(&rig.core, "on", json!({"now": true}));
    assert_eq!(on["room"], 90001, "{on}");
    let status = method(&rig.core, "status", json!({}));
    method(&rig.core, "off", json!({}));
    normalized(status, &rig.dir.path().to_string_lossy())
}

/// 直播开着时的输出一个字都不变：登录了（开的时候查到昵称）、凭据文件读不出（照匿名连）两种，和改之前逐字一样。
/// `on-status.json` 是改之前（提交 bb815ec）的程序跑这个测试交出来的，临时目录换成了 `<dir>`；施工 LV-18 在两份里各手加了
/// 歇多久那一句（沙盒那一句后面）和 `"rest": 12`；施工 LV-24 各手加了一轮最多说多久那一句（歇多久那一句后面）、
/// `"say_max": 12`（LV-26 把默认从 15 改成 12，两份里的数跟着改）、流量里的 `"capped": 0` 和「、说满停下 0 次」，施工 LV-28 甲
/// 把这几样又都手删了；施工 LV-30 丙在两份里各把歇多久那一句和 `"rest": 12` 手换成话多话少那一句和 `"talk"`、`"share"`，
/// 流量里手加了 `"gate"` 和闸放行的那一行；施工 LV-35 戊在两份里各把话多话少那一句换成「接弹幕：由模型判断」、`"talk"`、
/// `"share"` 换成 `"reply"`，流量里的 `"gate"` 换成 `"judged"`、`"accepted"`、`"busy"`，闸放行的那一行换成判断和引擎排满的
/// 那一行；施工 LV-40 甲在两份里各手加了 `"auto": "on"`；施工 LV-41 在两份里各手加了 `"budget": 8` 和「每分钟处理的弹幕：
/// 8 条」那一句（接弹幕那一句后面；施工 LV-48 丙把默认改成 6，两份里的数跟着改）、流量里的 `"late": 0` 和判断那一行里
/// 「等判断太久没用上 0 条」，沙盒默认改成关（己），`"sandbox"` 和沙盒那一句换成关着的；施工 LV-48 丁在两份的 `tally` 里
/// 各手加了 `"stale": 0`（重开时丢掉的）；施工 LV-49 乙在两份里各手加了「判断用的模型：跟随 Miyu 的设置」那一句（接弹幕
/// 那一句后面），别的没动；施工 LV-64 在两份里各手加了 `"air": "forced"`、流量里的 `"off_air": 0` 和在不在播那一句（第一行
/// 后面，`on` 方法是人手动开的；复核以后这里调的是 `on --now`，那一句跟着写 `miyu live on --now`）；施工 LV-71 在两份里各手加了
/// 流量里的 `"engine_late": 0` 和「给 AI 看的行」那一句末尾的「；等太久没轮到回答的 0 条」；施工 LV-80 在两份里各手加了
/// `"screen"` 和直播画面那一句（沙盒那一句后面；测试里没有 OBS）。
#[test]
fn on_status_is_unchanged() {
    let named = rig("svc-on-named", Some(&encode(&fake_credentials())));
    let broken = rig("svc-on-broken", Some("FAKE-BROKEN-CONTENT"));
    let got = json!([on_status(&named), on_status(&broken)]);
    let before: Value = serde_json::from_str(include_str!("on-status.json")).unwrap();
    assert_eq!(got, before, "{got}");
}
