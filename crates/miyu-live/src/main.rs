//! 直播包 `live`（施工 LV-10）：把直播间的弹幕和礼物筛过以后记进一个会话，把这个会话交给对话引擎（总线上的
//! `conversation`），让 AI 在直播里听主播说话、看弹幕、开口回答。
//!
//! 核心照清单 `[process] args` 带 `serve` 拉起（[`service`]），设置里有直播间号就自己连上（施工 LV-40 甲）；人敲
//! `miyu live …` 时核心把后面的参数原样交过来：命令当本机的头连核心（[`head`]），调在跑的那个进程的方法，把它交回的
//! 字打印出来。

mod accounts;
mod air;
mod auto;
mod bench;
mod cap;
mod clock;
mod desk;
mod eventlog;
mod feed;
mod head;
mod human;
mod intro;
mod judge;
mod lines;
mod lineup;
mod login;
mod model;
mod pump;
mod qrart;
mod reply;
mod sandbox;
mod scene;
mod screen;
mod service;
mod settings;
mod source;
mod stage;
mod standing;
mod subtitle_page;
mod subtitles;
#[cfg(test)]
mod testdir;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
mod title;
mod traffic;
mod turns;
mod words;
mod wrap;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use miyu_ext::Extension;
use serde_json::{Value, json};

use crate::accounts::{BiliPassport, FileVault, OfflinePassport};
use crate::clock::SystemClock;
use crate::feed::ReplayOpener;
use crate::head::Head;
use crate::login::Passport;
use crate::source::{BiliOpener, Opener};

const USAGE: &str = "With a room number in the settings, the package connects to that room by itself while it runs.
usage: miyu live on [ROOM]   connect now (to ROOM, or to the room in the settings) and resume after off;
                             the AI joins in once the room is live
       miyu live on [ROOM] --now
                             same, and the AI joins in now whether or not the room is live, until off
       miyu live off         stop, and stay stopped until miyu live on
       miyu live status      the room, the connection, the login, the subtitle files
       miyu live login       log in by scanning a QR code
       miyu live logout      forget the login
to make the AI stop talking without leaving the room: miyu listen stop";

/// `miyu live login` 多久问一次、最多等多久。
const LOGIN_POLL: Duration = Duration::from_secs(2);
const LOGIN_MAX: Duration = Duration::from_mins(10);

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let (method, params) = match words.as_slice() {
        ["serve"] => {
            serve();
            return ExitCode::SUCCESS;
        }
        ["on", rest @ ..] => {
            let Some(params) = on_params(rest) else {
                eprintln!("{USAGE}");
                return ExitCode::FAILURE;
            };
            ("on", params)
        }
        ["off"] => ("off", json!({})),
        ["status"] | [] => ("status", json!({})),
        ["login"] => return login(),
        ["logout"] => ("logout", json!({})),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    match connect().and_then(|mut head| ask(&mut head, method, &params)) {
        Ok(answer) => {
            print(&answer);
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("miyu live: {why}");
            ExitCode::FAILURE
        }
    }
}

/// `miyu live on` 后面的词：最多一个房间号、最多一个 `--now`，先后不论（施工 LV-64 复核）。别的写法是 `None`。
fn on_params(words: &[&str]) -> Option<Value> {
    let mut params = json!({});
    for word in words {
        if *word == "--now" {
            if params.get("now").is_some() {
                return None;
            }
            params["now"] = true.into();
        } else if word.starts_with('-') || params.get("room").is_some() {
            return None;
        } else {
            params["room"] = (*word).into();
        }
    }
    Some(params)
}

fn serve() {
    let state = std::env::var_os("MIYU_STATE_DIR").map(PathBuf::from);
    let replay = ReplayOpener::from_env();
    let offline = replay.is_some();
    let opener: Arc<dyn Opener> = match replay {
        Some(replay) => Arc::new(replay),
        None => Arc::new(BiliOpener),
    };
    let passport: Arc<dyn Passport> = if offline {
        Arc::new(OfflinePassport)
    } else {
        Arc::new(BiliPassport::default())
    };
    let service = service::Service::new(
        state.as_deref(),
        opener,
        passport,
        Arc::new(FileVault::new(state.as_deref())),
        Arc::new(SystemClock::default()),
        offline,
    );
    let mut ext = Extension::new("miyu-live", env!("CARGO_PKG_VERSION"));
    service.register(&mut ext);
    ext.run();
}

fn connect() -> Result<Head, String> {
    let home = std::env::var_os("MIYU_HOME")
        .map(PathBuf::from)
        .ok_or("MIYU_HOME is not set; run it as `miyu live`.")?;
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.trim().is_empty());
    Head::connect(&home, "miyu-live", locale.as_deref())
}

/// 调在跑的直播包的 `method`。
fn ask(head: &mut Head, method: &str, params: &Value) -> Result<Value, String> {
    head.call(
        "package.call",
        &json!({"package": "live", "method": method, "params": params}),
    )
}

/// 打印方法交回的给人看的字。
fn print(answer: &Value) {
    for line in answer["text"].as_array().into_iter().flatten() {
        println!("{}", line.as_str().unwrap_or_default());
    }
}

/// `miyu live login`：同 AI 的工具走同一个方法，把二维码用字符画打印出来，每 2 秒问一次，直到登录了、出错或者等满
/// 10 分钟（二维码过期了方法自己换新的，再打印一次）。
fn login() -> ExitCode {
    let mut head = match connect() {
        Ok(head) => head,
        Err(why) => {
            eprintln!("miyu live: {why}");
            return ExitCode::FAILURE;
        }
    };
    let began = Instant::now();
    let mut last = String::new();
    while began.elapsed() < LOGIN_MAX {
        let answer = match ask(&mut head, "login", &json!({})) {
            Ok(answer) => answer,
            Err(why) => {
                eprintln!("miyu live: {why}");
                return ExitCode::FAILURE;
            }
        };
        let status = answer["status"].as_str().unwrap_or_default().to_string();
        if status != last || status == "pending" {
            print(&answer);
            if let Some(art) = answer["art"].as_str() {
                println!("{art}");
            }
        }
        if matches!(status.as_str(), "success" | "already_logged_in") {
            return ExitCode::SUCCESS;
        }
        last = status;
        std::thread::sleep(LOGIN_POLL);
    }
    ExitCode::FAILURE
}
