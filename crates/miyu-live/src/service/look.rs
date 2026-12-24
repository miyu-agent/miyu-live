//! 总线上的 `stage.look`（施工 LV-80，约定在语音仓库 LV-79）：对话引擎开一轮以前问一次，把现在的画面放进直播会话，见
//! [`crate::screen`]。参数 `{"session", "venue", "owner"?}`，回 `{"seq"}`、`{"same": true}` 或者 `{}`。和 `stage.event` 一样
//! 不看是谁调的：能调的只有总线上的软件包。

use std::sync::Arc;

use miyu_ext::{Core, Extension, Method};
use serde_json::{Value, json};

use super::Service;
use crate::clock::Clock;
use crate::eventlog::EventLog;
use crate::screen::Screen;
use crate::settings::Settings;

/// 给对话引擎的时限：它自己最多等 1.5 秒，这里留一点余地。
const WAIT_MS: u64 = 3_000;

/// 直播画面的那一头，对着这台机器上的 OBS。测试里对着一个没有的：不看真的配置、不连真的 OBS。
pub(super) fn screen(log: &Arc<EventLog>, clock: &Arc<dyn Clock>) -> Screen {
    #[cfg(not(test))]
    let files = live_obs::ConfigFiles::standard();
    #[cfg(test)]
    let files = live_obs::ConfigFiles::at(Vec::new());
    Screen::new(
        Arc::clone(log),
        Arc::clone(clock),
        Arc::new(files),
        Box::new(live_obs::Tcp),
    )
}

impl Service {
    /// 登记 `stage.look`。
    pub(super) fn look_method(self: &Arc<Service>, ext: &mut Extension) {
        let service = Arc::clone(self);
        ext.method_with(
            Method::new("stage.look").timeout_ms(WAIT_MS),
            move |params, _, core| Ok(service.look(core, params)),
        );
    }

    /// `status`：AI 看不看得到画面，写进 `out`，那一句加进 `text`。`on` 是设置里开着。
    pub(super) fn tell_screen(
        &self,
        language: &str,
        on: bool,
        out: &mut Value,
        text: &mut Vec<String>,
    ) {
        let (seen, said) = self.screen.status(language, on);
        out["screen"] = seen;
        text.push(said);
    }

    /// 设置里关着的、不是正交着场景的那个会话的，回没有。
    fn look(&self, core: &Core, params: &Value) -> Value {
        let session = params["session"].as_str().unwrap_or_default();
        if !Settings::from_config(&core.config()).screen || !self.stage.has_scene(session) {
            return json!({});
        }
        self.screen.look(core, session, params["owner"] == true)
    }
}
