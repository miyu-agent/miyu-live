//! 后台日志（施工 LV-10 第三节戊）：一行一条 JSON，追加进状态目录的 `events.jsonl`。到了 [`FILE_MAX`] 就换一个文件：
//! `events.jsonl.1` 改名成 `.2`、`events.jsonl` 改名成 `.1`、另起一个，所以连现在的一共留最近 [`KEEP`] 个。
//!
//! 记的是对话引擎推来的字幕事件、筛子丢了什么、弹幕连接的状态、调核心被拒的。凭据从来不交到这里。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde_json::{Value, json};

/// 一个文件最大多少字节：8 MB。
pub const FILE_MAX: u64 = 8 * 1024 * 1024;
/// 连现在的一共留几个文件。
pub const KEEP: usize = 3;
/// 文件名。
pub const FILE: &str = "events.jsonl";

/// 后台日志。没有状态目录时什么都不写。
pub struct EventLog {
    path: Option<PathBuf>,
    max: u64,
    written: Mutex<u64>,
}

impl EventLog {
    /// 写进目录 `dir`。
    #[must_use]
    pub fn new(dir: Option<&Path>) -> EventLog {
        EventLog::with_limit(dir, FILE_MAX)
    }

    /// 同 [`EventLog::new`]，一个文件最大 `max` 字节。
    #[must_use]
    pub fn with_limit(dir: Option<&Path>, max: u64) -> EventLog {
        let path = dir.map(|dir| dir.join(FILE));
        let written = path
            .as_deref()
            .and_then(|path| std::fs::metadata(path).ok())
            .map_or(0, |meta| meta.len());
        EventLog {
            path,
            max,
            written: Mutex::new(written),
        }
    }

    /// 文件的路径（`status` 打印用）。
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// 记一条，时刻是现在（墙上时间）。
    pub fn note_now(&self, kind: &str, fields: Value) {
        self.note(
            crate::clock::Clock::unix_ms(&crate::clock::SystemClock::default()),
            kind,
            fields,
        );
    }

    /// 记一条：`at` 是 Unix 毫秒，`kind` 是哪一类，`fields` 的各项并进这一行（不是对象的放进 `value`）。
    pub fn note(&self, at: u64, kind: &str, fields: Value) {
        let Some(path) = &self.path else {
            return;
        };
        let mut line = json!({"at": at, "kind": kind});
        match fields {
            Value::Object(map) => {
                for (key, value) in map {
                    line[key] = value;
                }
            }
            Value::Null => {}
            other => line["value"] = other,
        }
        let mut text = line.to_string();
        text.push('\n');
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        if *written > 0 && *written + text.len() as u64 > self.max {
            rotate(path);
            *written = 0;
        }
        let appended = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut file| file.write_all(text.as_bytes()));
        match appended {
            Ok(()) => *written += text.len() as u64,
            Err(error) => eprintln!("miyu-live: {FILE}: {error}"),
        }
    }
}

/// 第 `n` 个旧文件的路径（`events.jsonl.<n>`）。
fn old(path: &Path, n: usize) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{n}"));
    PathBuf::from(name)
}

fn rotate(path: &Path) {
    // 最旧的那个被下一个改名盖掉（Windows 上改名也会替换已有的文件）。
    for n in (1..KEEP).rev() {
        let from = if n == 1 {
            path.to_path_buf()
        } else {
            old(path, n - 1)
        };
        if from.exists()
            && let Err(error) = std::fs::rename(&from, old(path, n))
        {
            eprintln!("miyu-live: {FILE}: {error}");
        }
    }
}

#[cfg(test)]
mod tests;
