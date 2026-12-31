//! 直播画面（施工 LV-80）：AI 动笔以前，对话引擎经总线叫 `stage.look`（语音仓库 LV-79），这里向 OBS 要一张它正在推的画面
//! （[`live_obs`]），记成直播会话里的一行旁听，附件是这张图，交回序号；引擎把它放进这一轮要回应的几条里，模型就看得到。
//!
//! - **谁记的**：平常记成 [`SCREEN`]，带 `trusted`：核心照一轮里的每一条判这一轮可不可信，不带的话主播直接叫它做的事也会被
//!   关进沙盒；和观众的弹幕合在一起，那一轮照旧不可信。引擎说这一轮全是主人说的（`owner` 是真），才记成主人：画面的序号
//!   最大，核心拿它当触发的那一条，不记成主人的话工具会以为开口的是外人。**没说的绝不能记成主人**，那样观众的弹幕开的轮
//!   就成了主人开的。
//! - **没变的不再放**：和上一张放进去的一格一格比（[`Thumb`]），改一个字都算变了，只是鼠标挪了地方的不算；
//!   没变、那一张用上了、放进去还不到 [`AGAIN_MS`] 的，回 `{"same": true}`。会话被压缩、清空了（引擎推来 `cleared`）、换了会话的一定重新放。
//! - **用上了**：放进去以后引擎真的开了一轮（推来 `round` 的 `started`）才算。没开成的（那一轮被收回了），那一行在会话里只
//!   剩一句字，模型没看到过图，下一次要重新放。
//! - **不拖**：向 OBS 要最多 [`OBS_WAIT`]；引擎最多等 [`PATIENCE`]，超过了它就不要了，这一张当没有放过。

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use live_obs::{Dial, Finder, Format, Found, Obs, Trouble};
use miyu_ext::Core;
use serde_json::{Map, Value, json};

use crate::clock::Clock;
use crate::eventlog::EventLog;
use crate::lines::OWNER;
use crate::scene;
use crate::settings::{self, Settings};
use crate::stage::Stage;

mod said;
mod thumb;

use thumb::Thumb;

/// 画面的身份。
pub const SCREEN: &str = "live:screen";
/// 画面的名字。
const NAME: &str = "screen";
/// 给模型看的那一张多宽（像素），高照比例。
const WIDTH: u32 = 1280;
/// JPEG 的质量。
const QUALITY: u8 = 80;
/// 没变的，过了这么久也重新放一张。
pub const AGAIN_MS: u64 = 300_000;
/// 向 OBS 要，从头到尾最多多久。
const OBS_WAIT: Duration = Duration::from_secs(1);
/// 存图、记进会话各最多等核心多久。
const CORE_WAIT: Duration = Duration::from_millis(400);
/// 引擎最多等多久（总线约定，语音仓库 LV-79）。
const PATIENCE: Duration = Duration::from_millis(1_500);
/// 图的 base64 最长多少字节：核心一行最长 1 MiB。
const DATA_MAX: usize = 1_000_000;

/// 上一张放进会话的。
struct Last {
    session: String,
    at: u64,
    thumb: Option<Thumb>,
    /// 放进去以后开过一轮：模型看到了。
    used: bool,
}

#[derive(Default)]
struct Memory {
    last: Option<Last>,
    /// 上一次从 OBS 拿到画面的时刻（没变、没放进会话的也算）。
    seen_at: Option<u64>,
    /// 上一次没拿到：为什么。
    trouble: Option<Trouble>,
    /// 放过几张，拼消息编号用。
    count: u64,
}

/// 直播画面的那一头。
pub struct Screen {
    obs: Mutex<Obs>,
    finder: Mutex<Arc<dyn Finder>>,
    memory: Mutex<Memory>,
    log: Arc<EventLog>,
    clock: Arc<dyn Clock>,
}

fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 拿到了什么。
enum Taken {
    /// 和上一张放进会话的一样。
    Same,
    /// 要放的一张：JPEG，和缩小了、比有没有变用的。
    New(Vec<u8>, Option<Thumb>),
}

impl Screen {
    /// 照 `finder` 找 OBS，经 `dial` 连。
    #[must_use]
    pub fn new(
        log: Arc<EventLog>,
        clock: Arc<dyn Clock>,
        finder: Arc<dyn Finder>,
        dial: Box<dyn Dial>,
    ) -> Screen {
        Screen {
            obs: Mutex::new(Obs::new(Box::new(Arc::clone(&finder)), dial)),
            finder: Mutex::new(finder),
            memory: Mutex::new(Memory::default()),
            log,
            clock,
        }
    }

    /// 换一个 OBS（测试用）。
    #[cfg(test)]
    pub fn watch(&self, finder: Arc<dyn Finder>, dial: Box<dyn Dial>) {
        *lock(&self.obs) = Obs::new(Box::new(Arc::clone(&finder)), dial);
        *lock(&self.finder) = finder;
    }

    /// 引擎要开一轮了：把现在的画面放进会话 `session`，交回给引擎的回应：放了的 `{"seq"}`，没变的 `{"same": true}`，没有
    /// 画面的 `{}`。`owner` 是引擎说这一轮全是主人说的。
    pub fn look(&self, core: &Core, session: &str, owner: bool) -> Value {
        let began = Instant::now();
        let mut obs = lock(&self.obs);
        let now = self.clock.now_ms();
        let taken = self.take(&mut obs, session, now);
        self.keep_track(now, taken.as_ref().err());
        let (picture, thumb) = match taken {
            Ok(Taken::New(picture, thumb)) => (picture, thumb),
            Ok(Taken::Same) => return json!({"same": true}),
            Err(_) => return json!({}),
        };
        let bytes = picture.len();
        let Some(seq) = self.place(core, session, owner, &picture) else {
            return json!({});
        };
        let took = began.elapsed();
        // 引擎等不及、已经开轮了：它不会把这一张放进去，当没有放过。
        lock(&self.memory).last = (took < PATIENCE).then(|| Last {
            session: session.to_string(),
            at: now,
            thumb,
            used: false,
        });
        self.log.note_now(
            "screen",
            json!({"seq": seq, "bytes": bytes, "ms": u64::try_from(took.as_millis()).unwrap_or(u64::MAX)}),
        );
        json!({"seq": seq})
    }

    /// 向 OBS 要一张，和上一张放进会话的比。
    fn take(&self, obs: &mut Obs, session: &str, now: u64) -> Result<Taken, Trouble> {
        let mut view = obs.view(now, OBS_WAIT)?;
        let picture = view.picture(Format::Jpeg(QUALITY), WIDTH)?;
        let thumb = Thumb::from_jpeg(&picture);
        let same = lock(&self.memory).last.as_ref().is_some_and(|last| {
            last.used
                && last.session == session
                && now.saturating_sub(last.at) < AGAIN_MS
                && last
                    .thumb
                    .as_ref()
                    .zip(thumb.as_ref())
                    .is_some_and(|(before, now)| before.still(now))
        });
        Ok(if same {
            Taken::Same
        } else {
            Taken::New(picture, thumb)
        })
    }

    /// 记下这一次拿没拿到；没拿到的原因和上一次不一样才写后台日志。
    fn keep_track(&self, now: u64, trouble: Option<&Trouble>) {
        let mut memory = lock(&self.memory);
        if trouble.is_none() {
            memory.seen_at = Some(now);
        }
        if memory.trouble.as_ref() != trouble {
            memory.trouble = trouble.cloned();
            self.log.note_now(
                "screen",
                json!({"trouble": trouble.map(|why| format!("{why:?}"))}),
            );
        }
    }

    /// 存下这张图、记成一行旁听，交回序号。不成的写一行后台日志。
    fn place(&self, core: &Core, session: &str, owner: bool, picture: &[u8]) -> Option<u64> {
        let data = BASE64.encode(picture);
        if data.len() > DATA_MAX {
            self.log
                .note_now("screen", json!({"too_big": picture.len()}));
            return None;
        }
        let call = |method: &str, params: Value| {
            core.call_within(method, params, CORE_WAIT)
                .map_err(|error| {
                    self.log.note_now(
                        "core",
                        json!({"method": method, "code": scene::code(&error), "message": error.message}),
                    );
                })
                .ok()
        };
        let at = self.clock.unix_ms();
        // 每张各用各的名字：核心照名字存进会话的附件目录，都叫一个名字的，每存一张要先读一遍前面的，满 1000 张就再也存不进
        // （施工 LV-94）。
        let name = format!("stream-{at}.jpg");
        let stored = call("blob.put", json!({"data": data, "name": name}))?;
        let count = {
            let mut memory = lock(&self.memory);
            memory.count += 1;
            memory.count
        };
        let speaker = if owner {
            json!({"external": OWNER})
        } else {
            json!({"external": SCREEN, "trusted": true})
        };
        let sent = call(
            "session.send",
            json!({"session": session, "text": text(at), "as": speaker,
                   "venue": {"msg": format!("{at}-screen-{count}"), "name": NAME, "ambient": true},
                   "attachments": [{"blob": stored["blob"], "name": stored["name"],
                                    "media_type": stored["media_type"]}]}),
        )?;
        sent["events"][0].as_u64()
    }

    /// 引擎推来的事件：开了一轮的，上一张算用上了；会话被压缩、清空了的，上一张不在上下文里了。
    pub fn heard(&self, events: &[Value]) {
        let mut memory = lock(&self.memory);
        for event in events {
            let Some(last) = memory.last.as_mut() else {
                return;
            };
            match event["kind"].as_str() {
                Some("round") if event["state"] == "started" => last.used = true,
                Some("cleared") if event["session"] == last.session.as_str() => memory.last = None,
                _ => {}
            }
        }
    }

    /// `status`：JSON 里的 `screen` 和那一句。`on` 是设置里开着。
    #[must_use]
    pub fn status(&self, language: &str, on: bool) -> (Value, String) {
        let memory = lock(&self.memory);
        let state = if on {
            // 上一次没打开、这会儿打开了的，还没有试过。
            let trouble = memory
                .trouble
                .as_ref()
                .filter(|why| !matches!(why, Trouble::Missing | Trouble::Off));
            match (lock(&self.finder).find(), trouble, memory.seen_at) {
                (Found::Missing, _, _) => said::State::Missing,
                (Found::Off, _, _) => said::State::Closed,
                (Found::On(_), Some(Trouble::Password), _) => said::State::Password,
                (Found::On(_), Some(_), _) => said::State::Unreachable,
                (Found::On(_), None, None) => said::State::Ready,
                (Found::On(_), None, Some(at)) => {
                    said::State::Seen(self.clock.now_ms().saturating_sub(at) / 1_000)
                }
            }
        } else {
            said::State::Off
        };
        (state.json(), state.say(language))
    }
}

/// 给模型看的那一句：直播的画面，和这一刻的时间（本机的时区）。
fn text(at: u64) -> String {
    let time = i64::try_from(at)
        .ok()
        .and_then(|at| jiff::Timestamp::from_millisecond(at).ok())
        .map(|at| {
            at.to_zoned(jiff::tz::TimeZone::system())
                .strftime("%H:%M:%S")
                .to_string()
        })
        .unwrap_or_default();
    format!("(picture of the stream at {time})")
}

/// 推来了改了的配置 `changed`：「让 AI 看直播画面」打开了的，重交一次场景，引擎才知道能要画面。关掉的不用：照旧来问，都回没有。
pub fn pushed(stage: &Stage, core: &Core, changed: &Map<String, Value>) {
    if settings::screen_changed(changed) && Settings::from_config(&core.config()).screen {
        stage.hand_anew();
    }
}

#[cfg(test)]
pub mod tests;
