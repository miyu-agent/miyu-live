//! 字幕（施工 LV-10 第三节戊）：对话引擎推来的事件写成两个给 OBS 读的文本文件，每次整份重写、先写临时文件再改名。
//!
//! - `subtitle-ai.txt`：AI 正在说的那一句（`saying`），切成几小段跟着语音一段一段出（施工 LV-78，[`chunks`]）。播完了
//!   （`said` 是 `finished`）最后一段再留 [`AI_LINGER_MS`] 清空，下一句紧接着来的直接换；被停下的（`held`、`stopped`）马上
//!   清空，同一句再来（`saying`）从第一段重新出。
//! - `subtitle-heard.txt`：最近听到并记下的一句话（`heard`），前面带说话人；8 秒以后清空。
//!
//! [`Subtitles`] 是确定性的状态机（不读时钟、不写文件）：交「现在的毫秒数」和一个事件，拿回要写的文件；
//! [`Subtitles::deadline`] 说下一次换段、清空的时刻，到点交 [`Subtitles::tick`]。[`Board`] 在自己的线程上照它写文件、记日志，
//! 所以 `stage.event` 收下就回，不等写盘。
//!
//! 另外写 `subtitle.js`（[`crate::subtitle_page`]，给 OBS 的浏览器来源用的网页读）：没有断行的原文，两份文本任何一份
//! 变了就重写一次、`seq` 加一。
//!
//! 写文件以前照宽度断行（施工 LV-44 戊，[`crate::wrap`]）：宽度是设置 `subtitle.width`（每行最多多少个汉字，0 是不断），
//! 服务收到推送、收到事件时交给 [`Board::set_width`]，写的线程每写一次现读一次，所以改了以后下一次写起照新的。AI 的一段最宽
//! 也照它（比 [`chunks::WIDEST`] 小的时候），改了以后下一句起照新的切。
//!
//! 下播关了场景（施工 LV-64）：[`Board::clear`] 让写的线程把两个文件都写成空的（引擎那一头正在说的那一句可能等不到
//! `said`）。

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::time::Duration;

use serde_json::{Value, json};

use crate::clock::Clock;
use crate::eventlog::EventLog;
use crate::subtitle_page::{PAGE_FILE, SCRIPT_FILE, ensure_page, script, write_file};
use crate::wrap::wrap;

pub mod chunks;

/// AI 的一句播完以后，最后一段再留多久。
pub const AI_LINGER_MS: u64 = 600;
/// 听到的那一句留多久：8 秒。
pub const HEARD_LINGER_MS: u64 = 8_000;
/// AI 那一句的文件名。
pub const AI_FILE: &str = "subtitle-ai.txt";
/// 听到的那一句的文件名。
pub const HEARD_FILE: &str = "subtitle-heard.txt";
/// 排着没写的事件最多几批；满了丢新来的、记数（引擎那一头不能等）。
pub const QUEUE_MAX: usize = 256;

/// 哪个文件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum File {
    /// `subtitle-ai.txt`。
    Ai,
    /// `subtitle-heard.txt`。
    Heard,
}

/// AI 正在说的那一句。
#[derive(Debug, Default)]
struct Line {
    /// 句子的编号；没在说的是 `None`。
    id: Option<Value>,
    /// 还没出的几段：什么时刻出、什么字，照先后。
    parts: VecDeque<(u64, String)>,
    clear_at: Option<u64>,
}

/// 字幕的状态机。
#[derive(Debug, Default)]
pub struct Subtitles {
    ai: Line,
    /// 听到的那一句什么时候清空。
    heard: Option<u64>,
    /// 设置里的每行最多多少个汉字，0 是不断行。
    width: u64,
}

impl Subtitles {
    /// 换每行最多多少个汉字：下一句起照它切。
    pub fn set_width(&mut self, width: u64) {
        self.width = width;
    }

    /// 交一个事件（第二节约定里的一条），拿回要整份重写的文件和内容。不认识的事件什么都不做。
    pub fn handle(&mut self, now: u64, event: &Value) -> Vec<(File, String)> {
        let text = event["text"].as_str().unwrap_or_default();
        match event["kind"].as_str() {
            Some("saying") => {
                let parts = chunks::timeline(text, self.width, event["duration_ms"].as_u64());
                let mut parts: VecDeque<(u64, String)> = parts
                    .into_iter()
                    .map(|(after, part)| (now.saturating_add(after), part))
                    .collect();
                let first = parts.pop_front().map(|(_, part)| part);
                self.ai = Line {
                    id: Some(event["id"].clone()),
                    parts,
                    clear_at: None,
                };
                vec![(File::Ai, first.unwrap_or_default())]
            }
            Some("said") if self.ai.id.as_ref() == Some(&event["id"]) => {
                if matches!(event["outcome"].as_str(), Some("held" | "stopped")) {
                    self.ai = Line::default();
                    return vec![(File::Ai, String::new())];
                }
                self.ai.clear_at = Some(now + AI_LINGER_MS);
                // 念完得比算的早：最后一段马上出来。
                let last = self.ai.parts.drain(..).next_back();
                last.into_iter().map(|(_, part)| (File::Ai, part)).collect()
            }
            Some("heard") => {
                let speaker = event["speaker"].as_str().unwrap_or_default();
                self.heard = Some(now + HEARD_LINGER_MS);
                vec![(File::Heard, format!("{speaker}: {text}"))]
            }
            _ => Vec::new(),
        }
    }

    /// 到点的：AI 的换到该出的那一段（晚了的直接到最近的一段），该清空的清空。
    pub fn tick(&mut self, now: u64) -> Vec<(File, String)> {
        let mut out = Vec::new();
        let due = self
            .ai
            .parts
            .iter()
            .take_while(|(at, _)| *at <= now)
            .count();
        if let Some((_, part)) = self.ai.parts.drain(..due).next_back() {
            out.push((File::Ai, part));
        }
        if self.ai.clear_at.is_some_and(|at| at <= now) {
            self.ai = Line::default();
            out.push((File::Ai, String::new()));
        }
        if self.heard.is_some_and(|at| at <= now) {
            self.heard = None;
            out.push((File::Heard, String::new()));
        }
        out
    }

    /// 两个都清空，不等到点：拿回要写的（两个文件都写成空的）。
    pub fn clear(&mut self) -> Vec<(File, String)> {
        self.ai = Line::default();
        self.heard = None;
        vec![(File::Ai, String::new()), (File::Heard, String::new())]
    }

    /// 下一次换段、清空的时刻；没有的是 `None`。
    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        let next = self.ai.parts.front().map(|(at, _)| *at);
        [next, self.ai.clear_at, self.heard]
            .into_iter()
            .flatten()
            .min()
    }
}

/// 交给写的线程的：一批事件，或者两个都清空。
enum Job {
    Events(Vec<Value>),
    Clear,
}

/// 写字幕和日志的那个线程的入口：`push` 不等，满了丢掉、记一笔。
pub struct Board {
    sender: SyncSender<Job>,
    dir: Option<PathBuf>,
    /// 每行最多多少个汉字的宽度（0 是不断行），写的线程每写一次读一次。
    width: Arc<AtomicU64>,
}

impl Board {
    /// 在 `dir`（这个包的状态目录）里写；起写的线程。没有目录时只记日志（日志也没有目录就什么都不写）。
    #[must_use]
    pub fn start(dir: Option<&Path>, log: Arc<EventLog>, clock: Arc<dyn Clock>) -> Board {
        let (sender, received) = sync_channel(QUEUE_MAX);
        let folder = dir.map(Path::to_path_buf);
        let writer = folder.clone();
        if let Some(dir) = &folder
            && let Err(error) = ensure_page(dir)
        {
            log.note(clock.unix_ms(), "subtitle", json!({"error": error}));
        }
        let width = Arc::new(AtomicU64::new(crate::settings::SUBTITLE_WIDTH));
        let reader = Arc::clone(&width);
        std::thread::spawn(move || {
            run(&received, writer.as_deref(), &log, clock.as_ref(), &reader);
        });
        Board {
            sender,
            dir: folder,
            width,
        }
    }

    /// 换每行最多多少个汉字的宽度（0 是不断行）：下一次写文件起照它。
    pub fn set_width(&self, width: u64) {
        self.width.store(width, Ordering::SeqCst);
    }

    /// 交一批事件；排满了交回 `false`。
    pub fn push(&self, events: Vec<Value>) -> bool {
        self.send(Job::Events(events))
    }

    /// 两个字幕都清空（施工 LV-64，下播关了场景）；排满了交回 `false`。
    pub fn clear(&self) -> bool {
        self.send(Job::Clear)
    }

    fn send(&self, job: Job) -> bool {
        match self.sender.try_send(job) {
            Ok(()) => true,
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => false,
        }
    }

    /// 字幕网页的路径（`status` 打印用）。
    #[must_use]
    pub fn page_path(&self) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join(PAGE_FILE))
    }

    /// 两个字幕文件的路径（`status` 打印用）。
    #[must_use]
    pub fn paths(&self) -> Option<(PathBuf, PathBuf)> {
        let dir = self.dir.as_ref()?;
        Some((dir.join(AI_FILE), dir.join(HEARD_FILE)))
    }
}

fn run(
    received: &Receiver<Job>,
    dir: Option<&Path>,
    log: &EventLog,
    clock: &dyn Clock,
    width: &AtomicU64,
) {
    let mut subtitles = Subtitles::default();
    // 没有断行的原文和写了几次，`subtitle.js` 用。
    let mut raw = (String::new(), String::new());
    let mut seq = 0_u64;
    // 起来时两个文件都写成空的：上一次留下的字不再显示，OBS 也有文件可读。
    if let Some(dir) = dir {
        for file in [File::Ai, File::Heard] {
            if let Err(error) = write(dir, file, "") {
                log.note(clock.unix_ms(), "subtitle", json!({"error": error}));
            }
        }
        write_script(dir, &raw, seq, log, clock);
    }
    loop {
        let wait = subtitles.deadline().map_or(Duration::from_hours(1), |at| {
            Duration::from_millis(at.saturating_sub(clock.now_ms()))
        });
        let writes = match received.recv_timeout(wait) {
            Ok(Job::Clear) => subtitles.clear(),
            Ok(Job::Events(events)) => {
                subtitles.set_width(width.load(Ordering::SeqCst));
                let mut writes = Vec::new();
                for event in &events {
                    log.note(clock.unix_ms(), "stage", json!({"event": event}));
                    writes.extend(subtitles.handle(clock.now_ms(), event));
                }
                writes.extend(subtitles.tick(clock.now_ms()));
                writes
            }
            Err(RecvTimeoutError::Timeout) => subtitles.tick(clock.now_ms()),
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if let Some(dir) = dir {
            let changed = !writes.is_empty();
            for (file, text) in writes {
                match file {
                    File::Ai => raw.0.clone_from(&text),
                    File::Heard => raw.1.clone_from(&text),
                }
                let text = wrap(&text, width.load(Ordering::SeqCst));
                if let Err(error) = write(dir, file, &text) {
                    log.note(clock.unix_ms(), "subtitle", json!({"error": error}));
                }
            }
            if changed {
                seq += 1;
                write_script(dir, &raw, seq, log, clock);
            }
        }
    }
}

/// 重写 `subtitle.js`：没有断行的原文。
fn write_script(dir: &Path, raw: &(String, String), seq: u64, log: &EventLog, clock: &dyn Clock) {
    if let Err(error) = write_file(dir, SCRIPT_FILE, &script(&raw.0, &raw.1, seq)) {
        log.note(clock.unix_ms(), "subtitle", json!({"error": error}));
    }
}

/// 整份重写：先写临时文件再改名，OBS 读不到写了一半的。
///
/// # Errors
///
/// 写不进去、改不了名：为什么。
pub fn write(dir: &Path, file: File, text: &str) -> Result<(), String> {
    let name = match file {
        File::Ai => AI_FILE,
        File::Heard => HEARD_FILE,
    };
    write_file(dir, name, text)
}

#[cfg(test)]
mod tests;
