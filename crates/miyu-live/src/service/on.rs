//! `on` 方法（从 `service.rs` 挪过来，施工 LV-64 复核改的）：`miyu live on [房间号]` 解除停住、马上连，之后照在不在播算
//! （同包自己连）；带 `now`（`miyu live on --now`）的不管在不在播马上交场景，直到 `off`、换直播间、包重新起来。
//!
//! 不带 `now` 的：回话第一句同原来；直播间没在播的另加一句「现在没在播，开播以后自动开始，想马上开用 `--now`」。新连上的
//! 还没读到在不在播，先等一会儿（最多 [`WAIT_MS`]，连上了、读到了就不等）；等满了还不知道的另加「还不知道」那一句。

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use miyu_ext::{Core, MethodError};
use serde_json::{Value, json};

use super::{Service, refusal};
use crate::air::View;
use crate::human::{Say, say};
use crate::settings;

/// 不带 `now` 的 `on` 新连上时最多等多久读到在不在播：5 秒（测试里是 0，等的测试自己设）。
#[cfg(not(test))]
pub const WAIT_MS: u64 = 5_000;
/// 测试里不等（不说在不在播的假直播间不用每次都等满）。
#[cfg(test)]
pub const WAIT_MS: u64 = 0;

/// 等的时候多久看一次。
const POLL: Duration = Duration::from_millis(50);

impl Service {
    pub(super) fn on(&self, core: &Core, params: &Value) -> Result<Value, MethodError> {
        let language = core.language();
        let room = match &params["room"] {
            Value::Number(number) => number.as_u64().filter(|room| *room > 0),
            Value::String(text) => settings::room(text),
            Value::Null | Value::Bool(_) | Value::Array(_) | Value::Object(_) => None,
        };
        if room.is_none() && !params["room"].is_null() {
            return Err(MethodError::new(
                "bad_params",
                say(&language, Say::NoRoom, &[]),
            ));
        }
        let now = params["now"] == true;
        let venue = self
            .on_now(core, room, now)
            .map_err(|error| refusal(&language, &error))?;
        let mut text = vec![say(
            &language,
            Say::On,
            &[&venue.room.to_string(), &venue.session],
        )];
        let mut out = json!({"room": venue.room, "session": venue.session});
        if !now && let Some(view) = self.air_after_on() {
            out["air"] = view.code().into();
            match view {
                View::Waiting => text.push(say(&language, Say::OnWaiting, &[])),
                View::Checking => text.push(say(&language, Say::OnChecking, &[])),
                View::Forced | View::Live | View::Unknown => {}
            }
        }
        out["text"] = text.into();
        Ok(out)
    }

    /// 不带 `now` 的 `on` 以后现在是哪一种：还不知道的等到知道，最多 `on_wait_ms`。关掉了（开着的被别的线程关了）是 `None`。
    fn air_after_on(&self) -> Option<View> {
        let wait = Duration::from_millis(self.keep.on_wait_ms.load(Ordering::SeqCst));
        let began = Instant::now();
        loop {
            let view = self.stage.snapshot()?.air;
            if view != View::Checking || began.elapsed() >= wait {
                return Some(view);
            }
            std::thread::sleep(POLL);
        }
    }
}
