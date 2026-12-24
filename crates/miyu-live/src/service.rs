//! 跑着的直播包：核心照清单带 `serve` 拉起，就绪以后设置里有直播间号就自己连上，做的事和 `on` 一样；没连成的过一会儿
//! 再试，`off` 关掉并且停住，直到 `on`、设置里的直播间号改了或者包重新起来（施工 LV-40 甲，[`crate::auto`]、`keep`）。
//!
//! 给自己的命令行用的方法（不进 `[export]`，只有人的头调得到）：`on`、`off`、`status`、`login`、`logout`。总线上提供
//! `stage.event`（对话引擎推来的字幕事件，收下就回）。AI 的工具 `live_login` 只在本机会话里给。
//!
//! 推来的配置看直播间号、沙盒开关、对话模型、接弹幕的规矩和每分钟处理的弹幕：直播间号改了马上换、清空了马上关、填上了马上开
//! （施工 LV-40 甲）；直播开着时马上改直播会话的沙盒（[`crate::sandbox`]，施工 LV-28 乙）、马上把新的规矩交给记行的
//! 那一头（[`crate::reply`]，施工 LV-35 丙）、马上换筛子的预算（施工 LV-41 乙）、马上给直播会话设对话模型（[`crate::model`]，
//! 施工 LV-65）。
//!
//! 直播间没在播的时候只连着、不把直播会话交给对话引擎（施工 LV-64，[`crate::air`]）；下播关了场景的时候清空字幕。
//! `status` 多一句说现在在播、没在播还是人手动开的（JSON 的 `air`）。`on` 和自己连一样照在不在播算，带 `now` 的
//! （`miyu live on --now`）不管在不在播都交（`on.rs`）。
//!
//! 不发系统通知（清单没有 `notify`），不放提示音。

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use miyu_ext::{Core, Extension, Method, MethodError, Reply, Tool};
use serde_json::{Value, json};

use crate::air::View;
use crate::clock::Clock;
use crate::eventlog::EventLog;
use crate::human::{Say, say};
use crate::login::{Answer, Failed, Login, Passport, Vault};
use crate::pump::Link;
use crate::scene::{BANNED_MAX, BANNED_WORD_MAX, Refused, TooMuch};
use crate::screen::{self, Screen};
use crate::settings::{self, Settings};
use crate::source::Opener;
use crate::stage::{OnError, Stage};
use crate::subtitles::Board;
use crate::{model, qrart, reply, sandbox, traffic, words};

/// 跑着的直播包。
pub struct Service {
    stage: Stage,
    login: Mutex<Login>,
    passport: Arc<dyn Passport>,
    vault: Arc<dyn Vault>,
    board: Board,
    /// 直播画面（施工 LV-80）。
    screen: Screen,
    log: Arc<EventLog>,
    /// 测试的假直播间开着：不发网络请求（不查登录态）。
    offline: bool,
    /// `on` 时查到存着的凭据失效了。
    stale: AtomicBool,
    /// 自己开（施工 LV-40 甲）。
    keep: keep::Keep,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Service {
    /// `state` 是这个包的状态目录（日志、字幕、二维码放这里）。
    #[must_use]
    pub fn new(
        state: Option<&Path>,
        opener: Arc<dyn Opener>,
        passport: Arc<dyn Passport>,
        vault: Arc<dyn Vault>,
        clock: Arc<dyn Clock>,
        offline: bool,
    ) -> Arc<Service> {
        let log = Arc::new(EventLog::new(state));
        Arc::new(Service {
            stage: Stage::new(opener, Arc::clone(&log), Arc::clone(&clock)),
            login: Mutex::new(Login::new(
                Arc::clone(&passport),
                Arc::clone(&vault),
                Arc::clone(&clock),
                state,
            )),
            passport,
            vault,
            keep: keep::Keep::new(Arc::clone(&clock)),
            screen: look::screen(&log, &clock),
            board: Board::start(state, Arc::clone(&log), clock),
            log,
            offline,
            stale: AtomicBool::new(false),
        })
    }

    /// 登记方法、工具；包就绪以后起自己开的线程（施工 LV-40 甲）。
    pub fn register(self: &Arc<Service>, ext: &mut Extension) {
        self.handlers(ext);
        let service = Arc::clone(self);
        ext.ready(move |core| service.keep_on(core));
    }

    /// 登记方法、工具、推来的配置的处理（测试直接用它，自己决定什么时候起自己开的线程）；装上直播会话被删、重开不成
    /// 时的钩子（照没开成排重试，施工 LV-48 丁）。
    fn handlers(self: &Arc<Service>, ext: &mut Extension) {
        let weak = Arc::downgrade(self);
        self.stage
            .when_reopen_fails(Arc::new(move |why: &crate::stage::OnError| {
                if let Some(service) = weak.upgrade() {
                    service.settle::<()>(&Err(why.clone()));
                }
            }));
        // 照在不在播交了场景：自己开的重试从头算；下播关了场景：清空字幕（施工 LV-64）。
        let weak = Arc::downgrade(self);
        self.stage.when_aired(Arc::new(move |on: bool| {
            let Some(service) = weak.upgrade() else {
                return;
            };
            if on {
                service.settle(&Ok(()));
            } else if !service.board.clear() {
                service
                    .log
                    .note_now("stage", json!({"dropped": "queue full"}));
            }
        }));
        let service = Arc::clone(self);
        ext.method_with(
            Method::new("on").timeout_ms(120_000),
            move |params, _, core| service.on(core, params),
        );
        let service = Arc::clone(self);
        ext.method_with(Method::new("off").timeout_ms(120_000), move |_, _, core| {
            Ok(service.off(core))
        });
        let service = Arc::clone(self);
        ext.method_with(Method::new("status"), move |_, _, core| {
            let settings = Settings::from_config(&core.config());
            Ok(service.status(&core.language(), &settings))
        });
        let service = Arc::clone(self);
        ext.method_with(Method::new("login"), move |_, _, core| {
            service.login(&core.language())
        });
        let service = Arc::clone(self);
        ext.method_with(Method::new("logout"), move |_, _, core| {
            service.logout(&core.language())
        });
        let service = Arc::clone(self);
        ext.method_with(Method::new("stage.event"), move |params, _, core| {
            let events = params["events"].as_array().cloned().unwrap_or_default();
            // 字幕的宽度照现在的配置（施工 LV-44 戊）。
            service
                .board
                .set_width(Settings::from_config(&core.config()).subtitle_width);
            service.stage.note_events(&events);
            service.screen.heard(&events);
            // 主线被清空了：补记直播的说明（施工 LV-52）。
            service.stage.cleared(core, &events);
            if !service.board.push(events) {
                service
                    .log
                    .note_now("stage", json!({"dropped": "queue full"}));
            }
            Ok(json!({}))
        });
        self.look_method(ext);
        self.listen(ext);
        let service = Arc::clone(self);
        ext.on_config(move |changed, core| {
            sandbox::pushed(&service.stage, core, changed);
            model::pushed(&service.stage, core, changed);
            screen::pushed(&service.stage, core, changed);
            reply::pushed(&service.stage, core, changed);
            service.stage.budget_pushed(core, changed);
            if settings::subtitle_changed(changed) {
                service
                    .board
                    .set_width(Settings::from_config(&core.config()).subtitle_width);
            }
            service.room_pushed(core, changed);
        });
        let service = Arc::clone(self);
        ext.tool(login_tool(), move |_, _| {
            match lock(&service.login).step() {
                Ok(answer) => Reply::text(answer.tool_json().to_string()),
                Err(failed) => Reply::failed(json!({"error": failed.code}).to_string()),
            }
        });
    }

    /// 要带的凭据：存着的；还不知道昵称的先查一次登录态（失效的不带，`status` 里写明）。假直播间不查、不带。
    fn credentials(&self) -> Option<live_bili::Credentials> {
        if self.offline {
            return None;
        }
        let credentials = self.vault.load()?;
        let mut login = lock(&self.login);
        if login.user().is_none() {
            match self.passport.who(&credentials) {
                Ok(Some(user)) => login.set_user(Some(user)),
                Ok(None) => {
                    self.stale.store(true, Ordering::SeqCst);
                    return None;
                }
                // 查不成（网络）不算失效：带上，连接认证被拒时再改成匿名。
                Err(_) => {}
            }
        }
        self.stale.store(false, Ordering::SeqCst);
        Some(credentials)
    }

    /// 关掉并且停住（施工 LV-40 甲）。设置里有直播间号的，回话后面加一句「还在、`on` 恢复」。
    fn off(&self, core: &Core) -> Value {
        let language = core.language();
        let mut out = match self.off_now(core) {
            Some(venue) => {
                json!({"off": true, "text": [say(&language, Say::Off, &[&venue.room.to_string()])]})
            }
            None => json!({"off": false, "text": [say(&language, Say::AlreadyOff, &[])]}),
        };
        if Settings::from_config(&core.config()).room.is_some()
            && let Some(text) = out["text"].as_array_mut()
        {
            text.push(say(&language, Say::OffKeepsRoom, &[]).into());
        }
        out
    }

    /// 现在的状态。凭据从来不在里面：只写登录了没有、昵称。`configured` 是现在的配置（沙盒关着时照它；接弹幕的规矩
    /// 开着、关着都照它：推来的改动马上生效，和记行的那一头用的是同一份）。
    /// 关着的时候也有登录那一行（施工 LV-16 甲），开着的时候的输出不受它影响。
    fn status(&self, language: &str, configured: &Settings) -> Value {
        let mut text = Vec::new();
        let mut out = json!({"on": false});
        let snapshot = self.stage.snapshot();
        let user = lock(&self.login).user().map(str::to_string);
        let tell = |what: Say, args: &[&str]| say(language, what, args);
        if let Some(now) = &snapshot {
            out = json!({"on": true, "room": now.venue.room, "venue": now.venue.id,
                         "session": now.venue.session, "auto": "on",
                         "budget": now.watch.budget});
            text.push(tell(
                Say::On,
                &[&now.venue.room.to_string(), &now.venue.session],
            ));
            // 在不在播（施工 LV-64）。
            out["air"] = now.air.code().into();
            text.push(tell(air_say(now.air), &[&now.watch.off_air.to_string()]));
            let (link, said) = match &now.watch.link {
                Link::Connecting => ("connecting", tell(Say::LinkConnecting, &[])),
                Link::Connected => ("connected", tell(Say::LinkConnected, &[])),
                Link::Retrying { why, retry_in_ms } => (
                    "retrying",
                    tell(Say::LinkRetrying, &[&(retry_in_ms / 1000).to_string(), why]),
                ),
                Link::Ended => ("ended", tell(Say::LinkEnded, &[])),
            };
            out["link"] = link.into();
            text.push(said);
            let (login, said) = if now.watch.rejected || self.stale.load(Ordering::SeqCst) {
                ("rejected", tell(Say::Rejected, &[]))
            } else if !now.watch.logged_in {
                ("anonymous", tell(Say::Anonymous, &[]))
            } else if let Some(user) = &user {
                ("logged_in", tell(Say::LoggedIn, &[user]))
            } else {
                ("logged_in", tell(Say::LoggedInUnknown, &[]))
            };
            out["login"] = login.into();
            text.push(said);
            let tally = now.tally;
            let counts = [
                tally.written,
                tally.send_failed,
                tally.write_failed,
                now.inbox_dropped,
            ]
            .map(|n| n.to_string());
            text.push(tell(Say::Tally, &counts.each_ref().map(String::as_str)));
            text.extend(traffic::lines(language, &now.watch, configured.reply.judge));
            out["traffic"] = traffic::json(&now.watch);
            out["tally"] = json!({"written": tally.written, "send_failed": tally.send_failed,
                "write_failed": tally.write_failed, "rescened": tally.rescened, "stale": tally.stale,
                "dropped": now.inbox_dropped});
        } else {
            // 关着的第一行说为什么关着：没有房间号、在重试、被 `off` 停住、还没试过（施工 LV-40 甲）。
            let (auto, said) = self.when_off(language, configured.room);
            for (key, value) in auto {
                out[key] = value;
            }
            text.push(said);
            let (login, said) = self.login_when_off(language, user.as_deref());
            out["login"] = login.into();
            text.push(said);
        }
        // 开着的照直播会话现在的（开着时改成了的照改成的，没改成的另加一句）；关着的照现在的配置（下一次 `on` 用它）。
        let (sandbox, said) = sandbox::status(language, snapshot.as_ref(), configured);
        out["sandbox"] = sandbox.into();
        text.extend(said);
        // 对话模型（施工 LV-65）：选的不可用、改用了默认的才说。
        model::tell(language, snapshot.as_ref(), configured, &mut out, &mut text);
        // 直播画面（施工 LV-80）。
        self.tell_screen(language, configured.screen, &mut out, &mut text);
        // 接弹幕（施工 LV-35 戊）：由模型判断还是都接。
        let gone = snapshot
            .as_ref()
            .and_then(|now| now.watch.judge_model_gone.clone());
        let (fields, said) = reply::status(language, &configured.reply, gone.as_ref());
        out["reply"] = fields;
        text.extend(said);
        // 开着时现在生效的每分钟处理的弹幕（施工 LV-41 乙；JSON 的 `budget` 在上面）。
        if let Some(now) = &snapshot {
            text.push(tell(Say::Budget, &[&now.watch.budget.to_string()]));
        }
        if let Some(user) = &user {
            out["user"] = user.clone().into();
        }
        if self.vault.unreadable() {
            out["credentials"] = "unreadable".into();
            // 关着的时候登录那一行已经是这一句了。
            if snapshot.is_some() {
                text.push(tell(Say::CredentialsUnreadable, &[]));
            }
        }
        if let Some((ai, heard)) = self.board.paths() {
            text.push(tell(Say::AiFile, &[&ai.to_string_lossy()]));
            text.push(tell(Say::HeardFile, &[&heard.to_string_lossy()]));
            out["subtitles"] =
                json!({"ai": ai.to_string_lossy(), "heard": heard.to_string_lossy()});
            if let Some(page) = self.board.page_path() {
                text.push(tell(Say::SubtitlePage, &[&page.to_string_lossy()]));
                out["subtitle_page"] = page.to_string_lossy().into();
            }
        }
        if let Some(path) = self.log.path() {
            text.push(tell(Say::LogFile, &[&path.to_string_lossy()]));
            out["log"] = path.to_string_lossy().into();
        }
        out["text"] = text.into();
        out
    }

    /// 直播关着时的登录那一行：`login` 字段和那一句。只读凭据文件，不发网络请求；昵称只用内存里已经知道的 `user`。
    fn login_when_off(&self, language: &str, user: Option<&str>) -> (&'static str, String) {
        let tell = |what: Say, args: &[&str]| say(language, what, args);
        let stored = self.vault.load().is_some();
        match (stored, user) {
            // 上一次开播时查到存着的凭据失效了：照样说失效，重新扫码成功以后才不说。
            (true, _) if self.stale.load(Ordering::SeqCst) => {
                ("rejected", tell(Say::Rejected, &[]))
            }
            (true, Some(user)) => ("logged_in", tell(Say::LoggedIn, &[user])),
            (true, None) => ("logged_in", tell(Say::LoggedInUnknown, &[])),
            (false, _) if self.vault.unreadable() => {
                ("unreadable", tell(Say::CredentialsUnreadable, &[]))
            }
            (false, _) => ("anonymous", tell(Say::Anonymous, &[])),
        }
    }

    /// 命令行的 `login`：同工具的那一步，另带给人看的字和二维码的字符画。
    fn login(&self, language: &str) -> Result<Value, MethodError> {
        let answer = lock(&self.login)
            .step()
            .map_err(|failed| login_failed(language, &failed))?;
        if answer.status == "success" {
            self.stale.store(false, Ordering::SeqCst);
        }
        let mut out = answer.tool_json();
        out["text"] = login_text(language, &answer).into();
        if let Some(art) = answer
            .qr_text
            .as_deref()
            .and_then(|url| live_bili::qr_modules(url).ok())
        {
            out["art"] = qrart::render(&art).into();
        }
        Ok(out)
    }

    fn logout(&self, language: &str) -> Result<Value, MethodError> {
        match lock(&self.login).logout() {
            Ok(()) => Ok(json!({"text": [say(language, Say::LoggedOut, &[])]})),
            Err(failed) => Err(login_failed(language, &failed)),
        }
    }
}

/// `status` 里在不在播的那一句。
fn air_say(view: View) -> Say {
    match view {
        View::Forced => Say::AirForced,
        View::Checking => Say::AirChecking,
        View::Live => Say::AirLive,
        View::Unknown => Say::AirUnknown,
        View::Waiting => Say::AirWaiting,
    }
}

fn login_text(language: &str, answer: &Answer) -> Vec<String> {
    let user = answer.user.as_deref().unwrap_or("?");
    match answer.status {
        "pending" => {
            let seconds = answer.expires_in.unwrap_or_default().to_string();
            let image = answer
                .qr_image
                .as_ref()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_default();
            vec![say(language, Say::ScanThis, &[&seconds, &image])]
        }
        "scanned" => vec![say(language, Say::Scanned, &[])],
        "success" => vec![say(language, Say::LoginDone, &[user])],
        "already_logged_in" => vec![say(language, Say::AlreadyLoggedIn, &[user])],
        _ => vec![say(language, Say::Waiting, &[])],
    }
}

fn login_failed(language: &str, failed: &Failed) -> MethodError {
    MethodError::new(
        failed.code,
        say(language, Say::LoginFailed, &[failed.code, &failed.message]),
    )
}

fn refusal(language: &str, error: &OnError) -> MethodError {
    match error {
        OnError::NoRoom => MethodError::new("no_room", say(language, Say::NoRoom, &[])),
        OnError::Refused(Refused::NoEngine) => {
            MethodError::new("no_engine", say(language, Say::NoEngine, &[]))
        }
        OnError::Refused(Refused::Busy) => MethodError::new("busy", say(language, Say::Busy, &[])),
        OnError::Refused(Refused::TooOldForBanned) => {
            MethodError::new("engine_too_old", say(language, Say::TooOldForBanned, &[]))
        }
        OnError::Refused(Refused::TooOldForRest) => {
            MethodError::new("engine_too_old", say(language, Say::TooOldForRest, &[]))
        }
        OnError::Banned(TooMuch::Words(count)) => MethodError::new(
            "too_many_banned",
            say(
                language,
                Say::BannedTooMany,
                &[&count.to_string(), &BANNED_MAX.to_string()],
            ),
        ),
        OnError::Banned(TooMuch::Long(index)) => MethodError::new(
            "banned_too_long",
            say(
                language,
                Say::BannedTooLong,
                &[&index.to_string(), &BANNED_WORD_MAX.to_string()],
            ),
        ),
        OnError::Refused(Refused::Core {
            method,
            code,
            message,
        }) => MethodError::new(
            "refused",
            say(language, Say::Refused, &[method, code, message]),
        ),
        OnError::Connect(why) => {
            MethodError::new("connect_failed", say(language, Say::Connect, &[why]))
        }
        OnError::Judge(why) => MethodError::new(
            "judge_broken",
            say(language, Say::JudgeBroken, &[&format!("{why:?}")]),
        ),
    }
}

/// 工具 `live_login` 的规格：没有参数；只在本机会话里给（不进场所会话）；会连平台。
fn login_tool() -> Tool {
    Tool::new("live_login", words::LOGIN_TOOL)
        .schema(json!({"type": "object", "properties": {}}))
        .access("network")
        .venues(&["local"])
        .display_name(json!({"zh": "直播平台扫码登录", "en": "Live platform login", "ja": "配信プラットフォームにログイン"}))
}

mod bus;
mod keep;
mod look;
mod on;
#[cfg(test)]
mod tests;
