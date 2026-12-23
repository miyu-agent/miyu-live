//! 包开着、设置里有直播间号就自己连（施工 LV-40 甲）。「现在该做什么」由 [`crate::auto`] 算，这里照做：包就绪以后的
//! 线程每秒问一次，`on`、`off` 两个方法和配置推送（直播间号改了）也经过这里。自己开走的是 `on` 的同一条路
//! （[`Service::open`]：凭据、假直播间不查登录、沙盒、禁词上限都在 `Stage` 那一步里），只是自己开的、不带 `--now` 的
//! `on` 只连着、等开播才交场景（`Stage::connect`，施工 LV-64），`on --now` 是人明确要马上开，马上交（`Stage::on`）。
//!
//! 先后：开、关、照设置换都拿着 `turn` 这一把锁做，一次只做一件（锁在 `Stage` 里，[`crate::stage::Stage::turn`]：直播
//! 会话被删了、记行的那一头重开时也拿它，施工 LV-48 丁；重开不成的走 [`Service::settle`]，照没开成排重试）。`off` 先在 [`Auto`] 里记下停住（不等锁，正卡在开的
//! 那一步里的自动开开完以后，下一次问就看得到），再等 `turn`，拿到以后再记一次停住、关掉。所以自动开已经决定要开、
//! 正卡在调核心的时候来了 `off`：`off` 等它开完，再把它刚开的关掉；之后每次问都看到停住，不会再开。`on` 在 `turn`
//! 里解除停住，和 `off` 谁后拿到锁照谁的。[`Auto`] 的锁只在算和记的那一下拿着，从来不在拿着它的时候去拿别的锁。

use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use miyu_ext::Core;
use serde_json::{Map, Value, json};

use super::{Service, lock, refusal};
use crate::auto::{Auto, Plan, View};
use crate::clock::Clock;
use crate::human::{Say, say};
use crate::scene::Venue;
use crate::settings::{self, Settings};
use crate::stage::OnError;

/// 就绪以后多久问一次。
const TICK: Duration = Duration::from_secs(1);

/// 自己开的状态和先后。
pub(super) struct Keep {
    clock: Arc<dyn Clock>,
    auto: Mutex<Auto>,
    /// 不带 `--now` 的 `on` 新连上时，最多等多久读到在不在播再回话（毫秒，`on.rs`；测试里是 0，要的自己设）。
    pub(super) on_wait_ms: AtomicU64,
    /// 听总线、隔一会儿问引擎场景还在不在（施工 LV-67，`bus.rs`）。
    pub(super) listen: super::bus::Listen,
}

impl Keep {
    pub(super) fn new(clock: Arc<dyn Clock>) -> Keep {
        Keep {
            clock,
            auto: Mutex::new(Auto::default()),
            on_wait_ms: AtomicU64::new(super::on::WAIT_MS),
            listen: super::bus::Listen::default(),
        }
    }

    pub(super) fn now_ms(&self) -> u64 {
        self.clock.now_ms()
    }

    /// 停住了没有（测试看 `off` 走到了哪一步）。
    #[cfg(test)]
    pub(super) fn paused(&self) -> bool {
        lock(&self.auto).paused()
    }
}

impl Service {
    /// 包就绪以后的线程（`Extension::ready`）：马上转一圈（[`Service::beat`]），以后每秒一圈，对话引擎刚就绪的不等那一秒
    /// （施工 LV-67），一直到进程结束。
    pub(super) fn keep_on(&self, core: &Core) {
        let mut rung = false;
        loop {
            self.beat(core, rung);
            rung = self.keep.listen.bell.wait(TICK);
        }
    }

    /// 对话引擎刚就绪（施工 LV-67）：因为它没就绪在等着重连的、丢了场景在等着重交的，都马上就试。
    pub(super) fn engine_back(&self) {
        lock(&self.keep.auto).engine_back();
        self.stage.engine_back();
    }

    /// 问一次「现在该做什么」、照做。
    pub(super) fn tick(&self, core: &Core) {
        let _turn = self.stage.turn();
        let room = Settings::from_config(&core.config()).room;
        let running = self.stage.snapshot().map(|now| now.venue.room);
        let plan = lock(&self.keep.auto).plan(self.keep.clock.now_ms(), room, running);
        match plan {
            Plan::Nothing => {}
            Plan::Close => {
                self.stage.off(core);
            }
            Plan::Open(room) => {
                // 自己连的连上了只是连着：重试的间隔不从头算，等场景交了（`Stage::when_aired` 的钩子）才从头算，
                // 交场景不成、关掉重来的接着翻倍（施工 LV-64）。
                let result = self.open(core, Some(room), false);
                if result.is_err() {
                    self.settle(&result);
                }
            }
        }
    }

    /// 推来的改了的配置里有直播间号：马上问一次（换到新的、清空的关掉、填上的开）。
    pub(super) fn room_pushed(&self, core: &Core, changed: &Map<String, Value>) {
        if settings::room_changed(changed) {
            self.tick(core);
        }
    }

    /// `on` 方法：解除停住，开（`room` 是命令行给的，没给的照设置），结果记下（没开成的照样排重试）。`now`（`--now`）
    /// 不管在不在播马上交场景；不带的同自己连，照在不在播算（施工 LV-64 复核改的）。
    pub(super) fn on_now(
        &self,
        core: &Core,
        room: Option<u64>,
        now: bool,
    ) -> Result<Venue, OnError> {
        let _turn = self.stage.turn();
        lock(&self.keep.auto).resume();
        let result = self.open(core, room, now);
        if now || result.is_err() {
            self.settle(&result);
        }
        result
    }

    /// `off` 方法：停住、关掉。交回关掉的直播间（本来就关着的是 `None`）。
    pub(super) fn off_now(&self, core: &Core) -> Option<Venue> {
        lock(&self.keep.auto).pause();
        let _turn = self.stage.turn();
        lock(&self.keep.auto).pause();
        self.stage.off(core)
    }

    /// 开：`on` 和自己开共用的那一条路。配置每次现读，凭据照 [`Service::credentials`]。`forced` 是 `on` 方法（马上交
    /// 场景、不管在不在播），不是的只连着、等开播（施工 LV-64）。
    fn open(&self, core: &Core, room: Option<u64>, forced: bool) -> Result<Venue, OnError> {
        let settings = Settings::from_config(&core.config());
        let credentials = self.credentials();
        if forced {
            self.stage.on(core, room, &settings, credentials)
        } else {
            self.stage.connect(core, room, &settings, credentials)
        }
    }

    /// 记下开的结果；没开成、该记日志的记一条 `auto`（原因码、多久以后再试）。不发通知、不放提示音。
    pub(super) fn settle<T>(&self, result: &Result<T, OnError>) {
        let note = {
            let mut auto = lock(&self.keep.auto);
            match result {
                Ok(_) => {
                    auto.opened();
                    None
                }
                Err(why) => auto.failed(self.keep.clock.now_ms(), why.clone()),
            }
        };
        if let Some(note) = note {
            self.log.note_now(
                "auto",
                json!({"why": note.code, "retry_in_ms": note.retry_in_ms}),
            );
        }
    }

    /// 直播关着时 `status` 的那一句和 JSON 的几格（`auto`，重试时另有 `retry_in_ms`、`why`）。`room` 是设置里的直播间号。
    pub(super) fn when_off(
        &self,
        language: &str,
        room: Option<u64>,
    ) -> (Map<String, Value>, String) {
        let view = lock(&self.keep.auto).view(self.keep.clock.now_ms(), room);
        let mut fields = Map::new();
        let said = match view {
            View::NoRoom => {
                fields.insert("auto".into(), "no_room".into());
                say(language, Say::AutoNoRoom, &[])
            }
            View::Paused => {
                fields.insert("auto".into(), "paused".into());
                say(language, Say::AutoPaused, &[])
            }
            View::Retrying { in_ms, why } => {
                fields.insert("auto".into(), "retrying".into());
                fields.insert("retry_in_ms".into(), in_ms.into());
                match why.and_then(|why| crate::auto::classify(&why).map(|(code, _)| (code, why))) {
                    Some((code, why)) => {
                        fields.insert("why".into(), code.into());
                        let reason = refusal(language, &why).message;
                        let reason = reason.trim_end_matches(['。', '.']);
                        let seconds = in_ms.div_ceil(1000).to_string();
                        say(language, Say::AutoRetrying, &[reason, &seconds])
                    }
                    // 还没试过：马上就试。
                    None => say(language, Say::StatusOff, &[]),
                }
            }
        };
        (fields, said)
    }
}
