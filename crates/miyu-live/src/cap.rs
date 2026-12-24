//! 直播会话的上下文上限（施工 LV-74）：上下文越大，AI 开口越慢（查过一周的真实请求，4 万 token 以内等第一个字 1 秒多，
//! 十几万以上要好几秒）。窗口有一百万 token 的模型，核心要到 85 万才自动压缩，直播会话从来没有压过；给会话设一个上限，
//! 压缩线跟着小，到线以前核心自己在后台压好。
//!
//! - **只设一次**：新造的会话造好就设；找回来的，状态目录的 [`FILE`] 里没有记过「给它设过」的设一次、记下。以后不再碰：人在
//!   会话里用 `/context` 改了的照人的。会话现在的上限读不到（要 `events.read`，这个包不要这项能力），所以没记过的会话里
//!   人以前自己设过的分不出来，会换成这里的。
//! - **先压一次**：只在给找回来的会话第一次设的时候。它可能早就超过了新的压缩线，不先压，开播以后第一条弹幕要等它压。连上
//!   直播间就压，没在播的时候没人等；要交场景的时候还没压完的先等着（[`Cap::ready`]），最多 [`WAIT_MS`]，到时间、出错都
//!   照常交。新造的会话是空的，不压。
//! - **怎么知道压完了**：每 [`PROBE_MS`] 再调一次 `session.compact`：还在压的回 `turn_running`；压完了、没有新内容的回
//!   `nothing_to_compact`，什么都不记（核心 `docs/zh/reference/sessions.md`）。又被收下的，是上一次没压成，或者这当中又
//!   有了够压的新内容，这一次已经重新开始压：探到这里就停，不再探第三次。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use miyu_ext::Core;
use serde_json::{Map, Value, json};

use crate::clock::Clock;
use crate::eventlog::EventLog;
use crate::scene;

/// 会话的上下文上限，单位 token。要的是压缩线在 8 万左右：每一轮多一张
/// 700 token 上下的画面（施工 LV-80），再低就压得太勤；真实记录里 4～8 万和 8～12 万 token 等第一个字只差 0.2 秒。核心的算法（`miyu-kernel` 的 `Compaction::line`）：
///
/// ```text
/// 压缩线 = min(上限 × 85%, 上限 − 输出预留 − 余量)
/// 输出预留 = min(模型的最大输出, 20000)，模型没报的是 20000
/// 余量 = min(13000, 上限 × 5%)
///
/// 105000 × 85% = 89250
/// 105000 − 20000 − 5250 = 79750    ← 小的这个
/// ```
///
/// 模型的最大输出不到 20000 的，输出预留跟着小，压缩线会高一些，最高到 89250。
pub const CONTEXT: u64 = 105_000;
/// 记录的文件名（照 `titled.json` 的样子，一个会话一项，值是设的上限）。
pub const FILE: &str = "context.json";
/// 多久探一次压完了没有。
pub const PROBE_MS: u64 = 1_000;
/// 要交场景的时候最多等多久压完：3 分钟。十五六万 token 的会话压一次量到过 80～103 秒；没压完就交出去的，人一说话引擎就打断手上的
/// 一轮，压缩跟着断、从头再来，模拟直播里近五分钟没有开口。
pub const WAIT_MS: u64 = 180_000;
/// 设上限、开始压、探一次，各最多等核心多久。
const CALL_WAIT: Duration = Duration::from_secs(5);

/// 正在压的那一个会话。
#[derive(Debug)]
struct Press {
    session: String,
    /// `session.compact` 收下过了；没有的是会话里正有一轮在跑，等它完了再压。
    started: bool,
    /// 下一次什么时候探（单调的毫秒）。
    next: u64,
    /// 从什么时候起等着交场景；没人等的是 `None`。
    since: Option<u64>,
}

/// 给直播会话设上下文上限、先压一次的那一个。
pub struct Cap {
    /// 状态目录，没有的记不了。
    dir: Option<PathBuf>,
    log: Arc<EventLog>,
    clock: Arc<dyn Clock>,
    press: Mutex<Option<Press>>,
}

impl Cap {
    /// 记录放在后台日志 `log` 的那个目录（状态目录）里。
    #[must_use]
    pub fn new(log: Arc<EventLog>, clock: Arc<dyn Clock>) -> Cap {
        Cap {
            dir: log.path().and_then(Path::parent).map(Path::to_path_buf),
            log,
            clock,
            press: Mutex::new(None),
        }
    }

    /// 会话刚造好（`created`）或者找回来、交场景以前：没设过的设一次；找回来的设成了就开始压，不等它压完。不成的只写一行
    /// 后台日志，不影响开直播，下一次开的时候再设。
    pub fn opened(&self, core: &Core, session: &str, created: bool) {
        // 没有状态目录的记不了，不能每次开都设一遍：只在新造的时候设。
        let done = self
            .dir
            .as_deref()
            .is_none_or(|dir| read(dir).contains_key(session));
        if !created && done {
            return;
        }
        let Some(context) = self.set(core, session) else {
            return;
        };
        self.record(session, context);
        if created {
            return;
        }
        *self.press() = Some(Press {
            session: session.to_string(),
            started: false,
            next: self.clock.now_ms().saturating_add(PROBE_MS),
            since: None,
        });
        self.probe(core, session);
    }

    /// 会话 `session` 还在压（或者等着压）没有。只看记着的，不调核心。
    #[must_use]
    pub fn pressing(&self, session: &str) -> bool {
        self.press()
            .as_ref()
            .is_some_and(|press| press.session == session)
    }

    /// 记行的那一头每转一圈问一次：会话 `session` 可以交场景了没有。在压的到了时候探一次。`waiting` 是现在就要交：从头一次
    /// 起最多等 [`WAIT_MS`]。
    pub fn ready(&self, core: &Core, session: &str, waiting: bool) -> bool {
        let now = self.clock.now_ms();
        {
            let mut held = self.press();
            let Some(press) = held.as_mut().filter(|press| press.session == session) else {
                return true;
            };
            if waiting {
                let since = *press.since.get_or_insert(now);
                if now.saturating_sub(since) >= WAIT_MS {
                    *held = None;
                    self.note(session, "compact", "timeout");
                    return true;
                }
            } else {
                press.since = None;
            }
            if now < press.next {
                return false;
            }
            press.next = now.saturating_add(PROBE_MS);
        }
        self.probe(core, session);
        !self.pressing(session)
    }

    /// 调一次 `session.compact`：第一次收下的是开始压了；还有一轮在跑的（在压的也是一轮）接着等；别的都不等了。
    fn probe(&self, core: &Core, session: &str) {
        let answer = core.call_within("session.compact", json!({"session": session}), CALL_WAIT);
        let mut held = self.press();
        let Some(press) = held.as_mut().filter(|press| press.session == session) else {
            return;
        };
        let said = match answer.map_err(|error| scene::code(&error)) {
            Ok(_) if !press.started => {
                press.started = true;
                "started".to_string()
            }
            Err(reason) if reason == "turn_running" => return,
            Ok(_) => {
                *held = None;
                "started_again".to_string()
            }
            Err(reason) => {
                let done = press.started && reason == "nothing_to_compact";
                *held = None;
                if done { "done".to_string() } else { reason }
            }
        };
        drop(held);
        self.note(session, "compact", said);
    }

    /// 设上限：太小的（`bad_params`，`data.min` 是最少要多少）照它再设一次。交回设成的那个数。
    fn set(&self, core: &Core, session: &str) -> Option<u64> {
        let mut context = CONTEXT;
        loop {
            let params = json!({"session": session, "context": context});
            let Err(error) = core.call_within("session.configure", params, CALL_WAIT) else {
                self.note(session, "context", context);
                return Some(context);
            };
            let reason = scene::code(&error);
            self.log.note_now(
                "core",
                json!({"method": "session.configure", "code": reason, "message": error.message}),
            );
            let least = error.data["min"]
                .as_u64()
                .filter(|_| reason == "bad_params")?;
            if context != CONTEXT || least <= CONTEXT {
                return None;
            }
            context = least;
        }
    }

    /// 后台日志记一条 `context`：会话和一格。
    fn note(&self, session: &str, key: &str, value: impl Into<Value>) {
        let mut fields = json!({"session": session});
        fields[key] = value.into();
        self.log.note_now("context", fields);
    }

    fn press(&self) -> MutexGuard<'_, Option<Press>> {
        self.press.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 记下：这个会话设过了。写不成的写一行后台日志：下次开会话会再设一次。
    fn record(&self, session: &str, context: u64) {
        let Some(dir) = self.dir.as_deref() else {
            return;
        };
        let mut all = read(dir);
        all.insert(session.to_string(), context.into());
        let temp = dir.join(format!("{FILE}.tmp"));
        let saved = std::fs::create_dir_all(dir)
            .and_then(|()| std::fs::write(&temp, Value::Object(all).to_string()))
            .and_then(|()| std::fs::rename(&temp, dir.join(FILE)));
        if let Err(error) = saved {
            self.note(session, "save_error", error.to_string());
        }
    }
}

/// 整份记录；没有、坏了的当作空的。
fn read(dir: &Path) -> Map<String, Value> {
    std::fs::read_to_string(dir.join(FILE))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default()
}

#[cfg(test)]
pub mod tests;
