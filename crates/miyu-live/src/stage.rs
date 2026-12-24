//! `on` 和 `off`（施工 LV-10 第三节乙）。`on` 照先后做，哪一步不成就停下、把已经做的收回、交回原因：
//!
//! 1. 造会话（[`scene::open`]）。会话本来就留着，不收回。新造的、找回的没起过标题的起一个固定的标题（[`title`]，
//!    施工 LV-40 补）；被拒的记进后台日志，照常往下开。会话的对话模型也在这里照设置设好（[`SessionModel`]，施工 LV-65），
//!    同样不挡着往下开。
//! 2. 交场景（带禁词，`plain_after_ms` 交 0）、3. 报插件（[`scene::hand_over`]）。插件报不上、引擎太旧：关场景。
//! 4. 起弹幕的连接（[`Opener`]）。起不来：关场景。
//! 5. 起两个线程：弹幕的那一头（[`Pump`]，事件进筛子）和记行的那一头（[`Desk`]，不付费的观众弹幕判接不接、照先后
//!    交给引擎，施工 LV-35 丁）。
//!
//! 第 1 步以前先装好判官（[`Referee::load`]）：编进程序的原文或者出厂参数坏了是打包的错，`on` 拒绝并说明，什么都不调
//! （施工 LV-31 丙第 1 条）。
//!
//! `off`：停连接、关上排队（记行的那一头退出，要判的都不要了，问判官的线程收掉，不等判官）、关场景。会话留着，下次
//! `on` 同一个直播间接着用，要判的从空的开始。
//!
//! 直播会话被删了（核心回 `session_not_found`，施工 LV-48 丁）：记行的那一头照 `on` 的同一条路重开（[`Reopen`]，在
//! `reopen.rs`），拿的是和自动开、`off`、换房间同一把先后的锁（[`Stage::turn`]）；重开不成的关掉，交给
//! [`Stage::when_reopen_fails`] 的钩子去排重试。
//!
//! 开着的时候配置的沙盒开关改了：马上用 `session.configure` 改直播会话的（[`Stage::set_sandbox`]，施工 LV-28 乙）；
//! 接弹幕的规矩改了：马上交给记行的那一头（[`Stage::set_rules`]，施工 LV-35 丙）；对话模型改了：马上给直播会话设上
//! （[`Stage::set_model`]，施工 LV-65）。
//!
//! 在不在播（施工 LV-64，[`crate::air`]）：`on` 是人明确要开，照上面的先后马上交场景，之后不管在不在播都交着
//! （[`Air::forced`]）。自己连（[`Stage::connect`]）走同一条路，只是第 2、3 步换成向引擎要 AI 的叫法（给筛子，
//! [`scene::names`]），场景等平台说在播、读不到在不在播的时候由记行的那一头交（`air.rs`），下播的关掉、连接留着。
//! 已经自己连着同一个直播间的再 `on`：马上交场景（还没交的），改成人手动开的。`off`、换直播间以后从头来。

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use live_bili::Credentials;
use live_sieve::Sieve;
use miyu_ext::Core;
use serde_json::{Value, json};

use crate::air::{Air, View};
use crate::cap::Cap;
use crate::clock::Clock;
use crate::desk::{Desk, Inbox, Signal, Tally};
use crate::eventlog::EventLog;
use crate::judge::{LoadError, Referee};
use crate::model::SessionModel;
use crate::pump::{Pump, Watch};
use crate::reply::Rules;
use crate::scene::{self, Refused, TooMuch, Venue};
use crate::settings::{self, Settings};
use crate::source::Opener;
use crate::standing::Standing;
use crate::title;

/// `on` 为什么不成。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnError {
    /// 直播间号没有填。
    NoRoom,
    /// 核心或者对话引擎拒了。
    Refused(Refused),
    /// 弹幕的连接起不来。
    Connect(String),
    /// 禁词超了交给引擎的上限（不截断）。
    Banned(TooMuch),
    /// 判官装不上：编进程序的原文或者出厂参数坏了（打包的错）。
    Judge(LoadError),
}

struct Running {
    venue: Venue,
    stop: Arc<AtomicBool>,
    pump: Option<JoinHandle<()>>,
    inbox: Arc<Inbox>,
    watch: Arc<Mutex<Watch>>,
    tally: Arc<Mutex<Tally>>,
    sandbox: bool,
    sandbox_failed: Option<String>,
    /// 要的每分钟处理的弹幕：推来改了的写进这里，弹幕的那一头照它换筛子的预算（施工 LV-41 乙）。
    budget: Arc<AtomicU64>,
    /// 在不在播、场景交了没有（施工 LV-64；弹幕的那一头、记行的那一头共用）。
    air: Arc<Mutex<Air>>,
}

/// 开着的时候的样子（`status` 用）。
#[derive(Debug, Clone)]
pub struct Snapshot {
    /// 直播间和会话。
    pub venue: Venue,
    /// 连接、筛子。
    pub watch: Watch,
    /// 记了多少。
    pub tally: Tally,
    /// 排满了丢掉的。
    pub inbox_dropped: u64,
    /// 直播会话现在的沙盒开关：开的时候交给 `venue.session` 的，开着时用 `session.configure` 改成了的照改成的。
    pub sandbox: bool,
    /// 开着时改沙盒没改成（施工 LV-28 乙）：核心回的原因码。改成了、配置又改回和 `sandbox` 一样的以后是 `None`。
    pub sandbox_failed: Option<String>,
    /// 在不在播、是不是人手动开的（施工 LV-64）。
    pub air: View,
    /// 不可用、直播会话已经改用默认的那个对话模型（施工 LV-65）。
    pub model_gone: Option<String>,
}

/// 直播间开着没有。
pub struct Stage {
    opener: Arc<dyn Opener>,
    log: Arc<EventLog>,
    clock: Arc<dyn Clock>,
    running: Arc<Mutex<Option<Running>>>,
    /// 开、关、换房间、重开一次只做一件（施工 LV-40 的 `turn`，LV-48 挪到这里，记行的那一头重开时也拿它）。
    turn: Arc<Mutex<()>>,
    /// 重开不成以后叫的（服务装上，排重试）。
    failed: Arc<Mutex<Option<Failed>>>,
    /// 直播的说明记成常驻的（施工 LV-56）：核心认不认 `keep`、哪些会话核心会补。
    standing: Arc<Standing>,
    /// 开播交了场景、下播关了场景以后叫的（服务装上，下播时清空字幕，施工 LV-64）。
    aired: Arc<Mutex<Option<Aired>>>,
    /// 直播会话照设置用哪个对话模型（施工 LV-65）。
    model: Arc<SessionModel>,
    /// 直播会话的上下文上限，和第一次设的时候先压的那一次（施工 LV-74）。
    cap: Arc<Cap>,
}

/// 重开不成以后叫的钩子：参数是为什么没开成。
pub type Failed = Arc<dyn Fn(&OnError) + Send + Sync>;

/// 照在不在播交了场景（`true`）、关了场景（`false`）以后叫的钩子（施工 LV-64）。
pub type Aired = Arc<dyn Fn(bool) + Send + Sync>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Stage {
    /// 弹幕从 `opener` 来。
    #[must_use]
    pub fn new(opener: Arc<dyn Opener>, log: Arc<EventLog>, clock: Arc<dyn Clock>) -> Stage {
        Stage {
            opener,
            model: Arc::new(SessionModel::new(Arc::clone(&log))),
            cap: Arc::new(Cap::new(Arc::clone(&log), Arc::clone(&clock))),
            log,
            clock,
            running: Arc::new(Mutex::new(None)),
            turn: Arc::new(Mutex::new(())),
            failed: Arc::new(Mutex::new(None)),
            standing: Arc::new(Standing::default()),
            aired: Arc::new(Mutex::new(None)),
        }
    }

    /// 拿先后的锁：开、关、换房间、重开一次只做一件（施工 LV-40 甲、LV-48 丁）。
    pub fn turn(&self) -> MutexGuard<'_, ()> {
        lock(&self.turn)
    }

    /// 交给记行的那一头的重开：和这里共用开着的样子、先后的锁、钩子、后台日志。
    fn reopener(&self) -> Reopen {
        Reopen {
            running: Arc::clone(&self.running),
            turn: Arc::clone(&self.turn),
            failed: Arc::clone(&self.failed),
            log: Arc::clone(&self.log),
            standing: Arc::clone(&self.standing),
            aired: Arc::clone(&self.aired),
            model: Arc::clone(&self.model),
            cap: Arc::clone(&self.cap),
        }
    }

    /// 直播会话被删、重开又不成时叫 `hook`（关掉以后）：服务用它照自己开的那一套排重试（施工 LV-48 丁）。
    pub fn when_reopen_fails(&self, hook: Failed) {
        *lock(&self.failed) = Some(hook);
    }

    /// 照在不在播交了、关了场景以后叫 `hook`（服务用它在下播时清空字幕，施工 LV-64）。
    pub fn when_aired(&self, hook: Aired) {
        *lock(&self.aired) = Some(hook);
    }

    /// 开（人用 `miyu live on` 开的）：直播间号用 `room`，没给的用配置的。马上交场景，之后不管在不在播都交着。已经开着
    /// 同一个直播间的不重开：场景还没交的马上交（交不成的照旧连着、交回原因），改成人手动开的；开着别的先关掉。
    ///
    /// # Errors
    ///
    /// 哪一步不成（已经做的都收回了）。
    pub fn on(
        &self,
        core: &Core,
        room: Option<u64>,
        settings: &Settings,
        credentials: Option<Credentials>,
    ) -> Result<Venue, OnError> {
        self.start(core, room, settings, credentials, true)
    }

    /// 自己连（施工 LV-40 甲、LV-64）：同 [`Stage::on`]，只是先不交场景，向引擎要 AI 的叫法（给筛子），等平台说在不在播。
    /// 已经开着同一个直播间的什么都不做（人手动开的照旧是人手动开的）。
    ///
    /// # Errors
    ///
    /// 哪一步不成（已经做的都收回了）。
    pub fn connect(
        &self,
        core: &Core,
        room: Option<u64>,
        settings: &Settings,
        credentials: Option<Credentials>,
    ) -> Result<Venue, OnError> {
        self.start(core, room, settings, credentials, false)
    }

    fn start(
        &self,
        core: &Core,
        room: Option<u64>,
        settings: &Settings,
        credentials: Option<Credentials>,
        forced: bool,
    ) -> Result<Venue, OnError> {
        let room = room.or(settings.room).ok_or(OnError::NoRoom)?;
        scene::check_banned(&settings.banned).map_err(OnError::Banned)?;
        let referee = Arc::new(Referee::load().map_err(OnError::Judge)?);
        let mut running = lock(&self.running);
        if let Some(now) = running.as_ref()
            && now.venue.room == room
        {
            if forced {
                self.force(core, now, &settings.banned)?;
            }
            return Ok(now.venue.clone());
        }
        if let Some(previous) = running.take() {
            self.stop(core, previous);
        }
        let (venue, look) = self.open(core, room, settings)?;
        // 会话还在压的（施工 LV-74）先不交，记行的那一头等它压完再交。
        let hand = forced && !self.cap.pressing(&venue.session);
        let names = self.hand_or_name(core, &venue, &settings.banned, hand)?;
        let logged_in = credentials.is_some();
        let source = match self.opener.open(room, credentials) {
            Ok(source) => source,
            Err(why) => {
                if hand {
                    self.close(core, &venue);
                }
                return Err(OnError::Connect(why));
            }
        };
        let air = Arc::new(Mutex::new(Air::new(forced, hand)));
        let inbox = Arc::new(Inbox::default());
        let tally = Arc::new(Mutex::new(Tally::default()));
        let watch = Arc::new(Mutex::new(Watch {
            logged_in,
            ..Watch::default()
        }));
        let desk = Desk::new(
            core.clone(),
            venue.clone(),
            Arc::clone(&self.log),
            Arc::clone(&tally),
            Arc::clone(&self.clock),
            referee,
        )
        .banned(settings.banned.clone())
        .watch(Arc::clone(&watch))
        .inbox(Arc::clone(&inbox))
        .rules(settings.reply.clone(), settings.persona.clone())
        .air(Arc::clone(&air))
        .reopen(self.reopener());
        // 记行的那一头不等它结束：`off` 关上排队的以后，它做完手上这一条就出来。
        let desk = std::thread::Builder::new()
            .name("live-desk".into())
            .spawn(move || desk.run());
        let pump = Pump::new(
            room,
            source,
            Arc::clone(&self.opener),
            Sieve::new(settings.sieve(names)),
            Arc::clone(&inbox),
            Arc::clone(&self.log),
            Arc::clone(&self.clock),
            Arc::clone(&watch),
        );
        let budget = Arc::new(AtomicU64::new(settings.budget));
        let pump = pump.budget(Arc::clone(&budget)).air(Arc::clone(&air));
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let pump = desk.and_then(|_| {
            std::thread::Builder::new()
                .name("live-pump".into())
                .spawn(move || pump.run(&flag))
        });
        let pump = match pump {
            Ok(pump) => pump,
            Err(error) => {
                inbox.close();
                if hand {
                    self.close(core, &venue);
                }
                return Err(OnError::Connect(error.to_string()));
            }
        };
        *running = Some(Running {
            venue: venue.clone(),
            stop,
            pump: Some(pump),
            inbox,
            watch,
            tally,
            sandbox: settings.sandbox,
            sandbox_failed: None,
            budget,
            air,
        });
        drop(running);
        // 直播已经开好了再看，不拖慢开直播，也不拿着锁。
        if look {
            self.model.check(core, &venue.session);
        }
        Ok(venue)
    }

    /// 关：停连接、关场景。交回关掉的直播间（本来就关着的是 `None`）。
    pub fn off(&self, core: &Core) -> Option<Venue> {
        let previous = lock(&self.running).take()?;
        let venue = previous.venue.clone();
        self.stop(core, previous);
        Some(venue)
    }

    /// 对话引擎推来的字幕事件：数里面的「没念」（`withheld`）和「等太久、没轮到」（`dropped`，`why` 是 `late`，施工
    /// LV-71），分开记进这一次 `on` 的流量。别的事件不数（以前的「说满停下」`capped` 也是，施工 LV-28 甲；别的原因的
    /// `dropped` 也是）。开着的时候整批排进记行的那一头，记进 AI 最近说了的几轮（判官的条件用，施工 LV-35 丁）。
    pub fn note_events(&self, events: &[Value]) {
        let withheld = events
            .iter()
            .filter(|event| event["kind"] == "withheld")
            .count() as u64;
        self.note_withheld(withheld);
        let late = events
            .iter()
            .filter(|event| event["kind"] == "dropped" && event["why"] == "late")
            .count() as u64;
        if !events.is_empty()
            && let Some(now) = lock(&self.running).as_ref()
        {
            lock(&now.watch).engine_late += late;
            now.inbox.signal(Signal::Engine(events.to_vec()));
        }
    }

    /// 开着的时候配置的接弹幕的规矩变成了 `rules`（施工 LV-35 丙）：排进记行的那一头，对之后记进会话的弹幕生效，已经在
    /// 问判官的照旧。关着的什么都不做（下一次 `on` 照配置）。
    pub fn set_rules(&self, rules: Rules) {
        if let Some(now) = lock(&self.running).as_ref() {
            now.inbox.signal(Signal::Rules(rules));
        }
    }

    /// 推来的改了的配置里有每分钟处理的弹幕（施工 LV-41 乙）：开着的照现在的配置交给弹幕的那一头，它下一圈（最多 200
    /// 毫秒）换上筛子的预算；关着的什么都不做（下一次开照配置）。
    pub fn budget_pushed(&self, core: &Core, changed: &serde_json::Map<String, Value>) {
        if !settings::budget_changed(changed) {
            return;
        }
        let budget = Settings::from_config(&core.config()).budget;
        if let Some(now) = lock(&self.running).as_ref() {
            now.budget.store(budget, Ordering::SeqCst);
        }
    }

    /// 对话引擎推来 `n` 句「没念」（`withheld`）：记进这一次 `on` 的流量。关着的不记。
    pub fn note_withheld(&self, n: u64) {
        if let Some(now) = lock(&self.running).as_ref() {
            lock(&now.watch).withheld += n;
        }
    }

    /// 开着的样子。
    #[must_use]
    pub fn snapshot(&self) -> Option<Snapshot> {
        let running = lock(&self.running);
        let now = running.as_ref()?;
        Some(Snapshot {
            venue: now.venue.clone(),
            watch: lock(&now.watch).clone(),
            tally: *lock(&now.tally),
            inbox_dropped: now.inbox.dropped(),
            sandbox: now.sandbox,
            sandbox_failed: now.sandbox_failed.clone(),
            air: lock(&now.air).view(),
            model_gone: self.model.gone(),
        })
    }

    fn stop(&self, core: &Core, running: Running) {
        stop(core, &self.log, running);
    }

    fn close(&self, core: &Core, venue: &Venue) {
        close(core, &self.log, venue);
    }
}

/// 起标题（施工 LV-40 补，[`title`]）；被拒的记进后台日志，照常往下开。
fn entitle(
    core: &Core,
    log: &EventLog,
    venue: &Venue,
    created: bool,
    state: Option<&std::path::Path>,
) {
    if let Err(error) = title::ensure(core, venue, created, state) {
        log.note_now(
            "core",
            json!({"method": "session.set_meta", "code": scene::code(&error),
                   "message": error.message}),
        );
    }
}

/// 停连接、关上排队、关场景（`off`、换房间、重开不成都走这里）。场景没交的（没在播，施工 LV-64）不关。
fn stop(core: &Core, log: &EventLog, mut running: Running) {
    running.stop.store(true, Ordering::SeqCst);
    if let Some(pump) = running.pump.take() {
        let _ = pump.join();
    }
    running.inbox.close();
    if lock(&running.air).is_handed() {
        close(core, log, &running.venue);
    }
}

/// 关场景；不成的记进后台日志。
fn close(core: &Core, log: &EventLog, venue: &Venue) {
    if let Err(why) = scene::close(core, venue) {
        log.note_now("scene", json!({"close": format!("{why:?}")}));
    }
}

mod air;
mod lost;
mod reopen;
mod session;

pub use air::Handed;
pub use reopen::{Reopen, Reopened};

#[cfg(test)]
mod tests;
