//! 场景丢了自己接回去（施工 LV-67）：对话引擎单独重启过（软件包更新、崩溃）、场景的会话没了，它手里就没有场景了，又不会
//! 告诉这一头；没有弹幕的时候一直不知道，主播说的话进了语音助手自己的会话。
//!
//! 交着场景的时候隔几秒问引擎一次（[`Stage::look`]，在服务的线程上问，不占记行的那一头），引擎说没有场景了的，在共用的
//! [`crate::air::Air`] 里记下丢了，叫醒记行的那一头去重交（`air.rs`，和开播时交场景同一条路）。没交着的不问。
//!
//! 哪些算丢、哪些不算（逐条见施工单）：引擎没连着、在加载模型、一时没答，不算，等它好了再说；场景在别的包手里，不抢，空出来
//! 了再交；`off`、下播、清空直播间号是这一头自己关的，关了就不问了。

use std::sync::Arc;

use miyu_ext::Core;
use serde_json::json;

use super::{Stage, lock};
use crate::desk::Signal;
use crate::scene;

impl Stage {
    /// 交着场景的问引擎一次场景还在不在；不在了的叫记行的那一头重交。
    pub fn look(&self, core: &Core) {
        let running = lock(&self.running).as_ref().map(|now| {
            (
                now.venue.clone(),
                Arc::clone(&now.air),
                Arc::clone(&now.inbox),
            )
        });
        let Some((venue, air, inbox)) = running else {
            return;
        };
        let Some(time) = lock(&air).handed_time() else {
            return;
        };
        if scene::vacant(core) && lock(&air).lose(time) {
            self.log
                .note_now("scene", json!({"lost": venue.id, "session": venue.session}));
            inbox.signal(Signal::Air);
        }
    }

    /// 场景现在是不是交着、交的是不是会话 `session`（施工 LV-80：别的会话来要画面的不给）。
    #[must_use]
    pub fn has_scene(&self, session: &str) -> bool {
        lock(&self.running)
            .as_ref()
            .is_some_and(|now| now.venue.session == session && lock(&now.air).is_handed())
    }

    /// 交着场景的重交一次（施工 LV-80：交的时候说的话变了）：和丢了场景重交走同一条路，没交着的什么都不做。
    pub fn hand_anew(&self) {
        if let Some(now) = lock(&self.running).as_ref() {
            let mut air = lock(&now.air);
            if air.handed_time().is_some_and(|time| air.lose(time)) {
                now.inbox.signal(Signal::Air);
            }
        }
    }

    /// 对话引擎重新就绪了：丢了场景、在等它的马上重交。
    pub fn engine_back(&self) {
        if let Some(now) = lock(&self.running).as_ref() {
            lock(&now.air).engine_back();
            now.inbox.signal(Signal::Air);
        }
    }
}
