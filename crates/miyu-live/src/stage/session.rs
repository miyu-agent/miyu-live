//! 开着的时候对直播会话做的几件事，从 `stage.rs` 挪过来（施工 LV-64 挪的，没有改）：主线被清空以后补记直播的说明
//! （[`Stage::cleared`]，施工 LV-52、LV-56），配置的沙盒开关改了马上改直播会话的（[`Stage::set_sandbox`]，施工 LV-28 乙）；
//! 施工 LV-65 加了对话模型改了马上设（[`Stage::set_model`]），开的时候造会话的那一步（[`Stage::open`]）也从 `stage.rs` 挪过来。
//! 施工 LV-74 在造会话的那一步里加了设一次上下文上限（[`crate::cap`]）。

use miyu_ext::Core;
use serde_json::{Value, json};

use super::{OnError, Stage, entitle, lock};
use crate::desk::Signal;
use crate::intro;
use crate::scene::{self, Venue};
use crate::settings::Settings;

impl Stage {
    /// `on` 的第 1 步：造会话（或者找回来），照设置设好对话模型（施工 LV-65），设上下文上限、或者记成等着压（施工 LV-74），起
    /// 标题。一起交回开好以后要不要再看一眼选的对话模型还在不在（[`crate::model::SessionModel::check`]）。
    pub(super) fn open(
        &self,
        core: &Core,
        room: u64,
        settings: &Settings,
    ) -> Result<(Venue, bool), OnError> {
        let state = self.log.path().and_then(std::path::Path::parent);
        let (venue, created) =
            scene::open(core, room, settings, state, &self.standing).map_err(OnError::Refused)?;
        let look = self.model.opened(core, &venue.session, created);
        self.cap.opened(core, &venue.session, created);
        entitle(core, &self.log, &venue, created, state);
        Ok((venue, look))
    }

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
            Ok(()) => {
                let state = self.log.path().and_then(std::path::Path::parent);
                intro::record(state, &session, self.standing.kept(&session));
                self.log.note_now(
                    "intro",
                    json!({"session": session, "after": "cleared", "keep": self.standing.knows_keep()}),
                );
            }
            Err(error) => self.log.note_now(
                "core",
                json!({"method": "session.note", "code": scene::code(&error), "message": error.message}),
            ),
        }
    }

    /// 设置里的对话模型改了（施工 LV-65）：开着的当场照新的给直播会话设上，下一次回答生效，不另开会话；关着的什么都不做（下一次
    /// 开的时候照记录对）。会话被删了的交给记行的那一头重开（施工 LV-48 丁），重开的会话照现在的设置设。调核心的时候不拿着锁。
    pub fn set_model(&self, core: &Core) {
        let Some(session) = lock(&self.running)
            .as_ref()
            .map(|now| now.venue.session.clone())
        else {
            return;
        };
        if self.model.changed(core, &session).is_err()
            && let Some(now) = lock(&self.running).as_ref()
        {
            now.inbox.signal(Signal::Gone(session));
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
