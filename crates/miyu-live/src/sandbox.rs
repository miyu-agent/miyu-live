//! 沙盒改了马上生效（施工 LV-28 乙）：直播开着的时候，配置里的 `live.session.sandbox` 变了（核心推 `extension.config`，
//! 开发包交给 `Extension::on_config` 登记的处理，这时 `Core::config` 已经是新的），马上对直播会话调 `session.configure`
//! 带 `sandbox`（[`Stage::set_sandbox`]）。推来的别的项这里不管，照旧等下一次 `on`；关着的时候改的，下一次 `on` 照配置。
//!
//! `status` 里沙盒的那几句也在这里：开着的照直播会话现在的，关着的照配置；开着时没改成的另加一句，说原因码和现在的值。

use miyu_ext::Core;
use serde_json::{Map, Value};

use crate::human::{Say, say};
use crate::settings::{self, Settings};
use crate::stage::{Snapshot, Stage};

/// 推来了改了的配置 `changed`：有沙盒这一项的，照现在的配置改直播会话的（关着的、和现在一样的不调核心）。
pub fn pushed(stage: &Stage, core: &Core, changed: &Map<String, Value>) {
    if settings::sandbox_changed(changed) {
        stage.set_sandbox(core, Settings::from_config(&core.config()).sandbox);
    }
}

/// `status` 的沙盒：`sandbox` 字段的值（开着的照直播会话现在的，关着的照现在的配置，下一次 `on` 用它）和要印的句子。
#[must_use]
pub fn status(
    language: &str,
    snapshot: Option<&Snapshot>,
    configured: &Settings,
) -> (bool, Vec<String>) {
    let sandbox = snapshot.map_or(configured.sandbox, |now| now.sandbox);
    let mut text = vec![say(
        language,
        if sandbox {
            Say::SandboxOn
        } else {
            Say::SandboxOff
        },
        &[],
    )];
    if let Some(code) = snapshot.and_then(|now| now.sandbox_failed.as_deref()) {
        let still = if sandbox {
            Say::SandboxStillOn
        } else {
            Say::SandboxStillOff
        };
        text.push(say(language, still, &[code]));
    }
    (sandbox, text)
}
