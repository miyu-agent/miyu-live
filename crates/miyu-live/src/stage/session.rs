//! 开着的时候对直播会话做的两件事，从 `stage.rs` 挪过来（施工 LV-64 挪的，没有改）：主线被清空以后补记直播的说明
//! （[`Stage::cleared`]，施工 LV-52、LV-56），配置的沙盒开关改了马上改直播会话的（[`Stage::set_sandbox`]，施工 LV-28 乙）。

use miyu_ext::Core;
use serde_json::{Value, json};

use super::{Stage, lock};
use crate::desk::Signal;
use crate::scene;

impl Stage {
    /// 对话引擎推来主线被清空了（`{"kind": "cleared", "session"}`，施工 LV-52，语音仓库 LV-9 第二节的约定）：是现在开着的直播
    /// 会话的，重新记一次直播的说明（`intro.json` 的指纹照旧，记的还是同一段）。这个会话的说明是带着 `keep` 记进去、核心收了的
    /// 不补：核心自己补回来，再记会有两份（施工 LV-56，核心 KF-1）。不是现在的会话的、直播关着的不理；被拒的记进后台日志，不重试
    /// （下一次清空再补）。调核心的时候不拿着锁。
    pub fn cleared(&self, core: &Core, events: &[Value]) {
        let cleared: Vec<&str> = events
            .iter()
            .filter(|event| event["kind"] == "cleared")
            .filter_map(|event| event["session"].as_str())
            .collect();
        if cleared.is_empty() {
            return;
        }
        let Some(session) = lock(&self.running)
            .as_ref()
            .map(|now| now.venue.session.clone())
        else {
            return;
        };
        if !cleared.contains(&session.as_str()) {
            return;
        }
        if self.standing.kept(&session) {
            self.log.note_now(
                "intro",
                json!({"session": session, "after": "cleared", "kept_by_core": true}),
            );
            return;
        }
        match self.standing.note(core, &session) {
            // `keep` 是核心认不认常驻（施工 LV-56；`false` 的是旧核心，这里每次清空都补）。
            Ok(()) => self.log.note_now(
                "intro",
                json!({"session": session, "after": "cleared", "keep": self.standing.knows_keep()}),
            ),
            Err(error) => self.log.note_now(
                "core",
                json!({"method": "session.note", "code": scene::code(&error), "message": error.message}),
            ),
        }
    }

    /// 开着的时候配置的沙盒开关变成了 `wanted`（施工 LV-28 乙）。关着的什么都不做（下一次 `on` 照配置）。和直播会话现在的
    /// 一样的不调核心（之前没改成的那一条也去掉）；不一样的调 `session.configure` 改直播会话的：改成了照新的值记、
    /// 在后台日志里记一条 `sandbox`；核心回错的照旧的值，记下原因码（`status` 说没改成）。调核心的时候不拿着锁，
    /// 不挡 `status`；调完了直播已经关了、换了会话的不记。
    pub fn set_sandbox(&self, core: &Core, wanted: bool) {
        let session = {
            let mut running = lock(&self.running);
            let Some(now) = running.as_mut() else {
                return;
            };
            if now.sandbox == wanted {
                now.sandbox_failed = None;
                return;
            }
            now.venue.session.clone()
        };
        let result = core
            .call(
                "session.configure",
                json!({"session": session, "sandbox": wanted}),
            )
            .map_err(|error| scene::code(&error));
        let mut running = lock(&self.running);
        let Some(now) = running.as_mut().filter(|now| now.venue.session == session) else {
            return;
        };
        match result {
            Ok(_) => {
                now.sandbox = wanted;
                now.sandbox_failed = None;
                self.log.note_now("sandbox", json!({"on": wanted}));
            }
            Err(reason) => {
                // 会话被删了：交给记行的那一头重开（施工 LV-48 丁），重开的会话照现在的配置带沙盒开关。
                if reason == "session_not_found" {
                    now.inbox.signal(Signal::Gone(session));
                }
                now.sandbox_failed = Some(reason);
            }
        }
    }
}
