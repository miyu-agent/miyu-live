//! 对话引擎重启过、场景没了的时候自己接回去（施工 LV-67）：服务的那个线程什么时候问。
//!
//! - **听总线的**：直播要开着（开着或者设置里有直播间号）时订阅核心的 `bus` 流一次。装卸软件包、扩展起停、登记方法时核心推
//!   `bus.changed`（`docs/zh/reference/pushes.md`），里面说对话引擎就绪了的，摇一下铃（[`Bell`]）：服务的线程马上问场景还在
//!   不在；因为引擎没就绪在等着重连、重交的也马上试，不等排着的那个时刻。订阅掉了队（`resync`）的重新订，另摇一下铃。
//! - **隔一会儿问一次**：交着场景的时候每 [`ASK_MS`] 问一次（[`crate::stage::Stage::look`]），接住推送看不出来的（引擎没有
//!   重启、场景的会话被删了）和漏掉的推送。没交着场景的（没开、停着、没在播、没有直播间号）不问。
//!
//! 核心不认这个流的（旧核心）只靠隔一会儿问一次。

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use miyu_ext::{Core, Extension};
use serde_json::{Value, json};

use super::{Service, lock};
use crate::scene;
use crate::settings::Settings;

/// 交着场景的时候多久问一次引擎「场景还在不在」：5 秒。一次是经核心转的一个来回，引擎只读内存（开销见施工单）。
pub const ASK_MS: u64 = 5_000;

/// 叫醒服务的线程的铃：推送的线程摇，服务的线程等。摇了几下只算一下。
#[derive(Default)]
pub(super) struct Bell {
    rung: Mutex<bool>,
    wake: Condvar,
}

impl Bell {
    fn ring(&self) {
        *lock(&self.rung) = true;
        self.wake.notify_all();
    }

    /// 等人摇铃，最多 `wait`；摇过的（等之前摇的也算）交回 `true`。
    pub(super) fn wait(&self, wait: Duration) -> bool {
        let (mut rung, _) = self
            .wake
            .wait_timeout_while(lock(&self.rung), wait, |rung| !*rung)
            .unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *rung)
    }
}

/// 听总线和隔一会儿问一次的状态。
#[derive(Default)]
pub(super) struct Listen {
    pub(super) bell: Bell,
    /// 订过 `bus` 流了。
    subscribed: AtomicBool,
    /// 上一次问引擎的时刻（毫秒）。
    asked: AtomicU64,
}

impl Service {
    /// 登记总线的推送。
    pub(super) fn listen(self: &Arc<Service>, ext: &mut Extension) {
        let service = Arc::clone(self);
        ext.on("bus.changed", move |params, _| {
            if scene::ready(&params["names"]) {
                service.keep.listen.bell.ring();
            }
            Value::Null
        });
        let service = Arc::clone(self);
        ext.on("resync", move |params, _| {
            if params["stream"] == "bus" {
                service
                    .keep
                    .listen
                    .subscribed
                    .store(false, Ordering::SeqCst);
                service.keep.listen.bell.ring();
            }
            Value::Null
        });
    }

    /// 服务的线程转一圈：该订阅的先订阅（在头一次连引擎以前，这当中引擎就绪了也推得到），问一次「现在该做什么」，到了时候的
    /// 问引擎场景还在不在。`rung` 是铃摇过：对话引擎刚就绪。
    pub(super) fn beat(&self, core: &Core, rung: bool) {
        let listen = &self.keep.listen;
        if !listen.subscribed.load(Ordering::SeqCst)
            && (Settings::from_config(&core.config()).room.is_some()
                || self.stage.snapshot().is_some())
        {
            listen.subscribed.store(true, Ordering::SeqCst);
            if let Err(error) = core.call("subscribe", json!({"stream": "bus"})) {
                self.log.note_now(
                    "core",
                    json!({"method": "subscribe", "code": scene::code(&error),
                           "message": error.message}),
                );
            }
        }
        if rung {
            self.engine_back();
        }
        self.tick(core);
        let now = self.keep.now_ms();
        if rung || now.saturating_sub(listen.asked.load(Ordering::SeqCst)) >= ASK_MS {
            listen.asked.store(now, Ordering::SeqCst);
            self.stage.look(core);
        }
    }
}
