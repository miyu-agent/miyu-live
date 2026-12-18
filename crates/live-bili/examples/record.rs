//! 录真实报文：连一个直播间，把解开以后的每个包写成一行 JSON，原样存下前 50 个压缩包。
//!
//! 用法：`record <房间号> <秒数，最多 900> <输出目录>`
//!
//! 默认匿名连。环境变量 `LIVE_BILI_RECORD_CREDENTIALS` 给一个文件的路径时带登录连：文件照
//! `{"cookies": {名字: 值}}` 读（别的字段不看）。文件读不出、不是这个格式就以原因码 `credentials_unreadable` 退出，
//! 凭据不齐全以 `credentials_incomplete` 退出，都在发任何网络请求以前；凭据的值不进任何输出。
//!
//! 写出的文件：
//! - `messages.jsonl`：每行 `{"t":收到的 Unix 毫秒,"op":操作码,"body":正文}`；
//! - `compressed.hex`：前 50 个压缩包，每行一个，十六进制，含包头；
//! - `http-<序号>.json`：连接前调的每个接口：路径、状态码、交回的 Cookie 的名字；匿名时另存交回的正文，带登录时
//!   不存正文（里面有账号自己的信息和连接令牌），只存正文最外层的 `code`；
//! - `summary.txt`：结束时打印的记数，和这次是带登录还是匿名。
//!
//! 输出一共最多 200 MB，到了就停。

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use live_bili::{
    Client, Connection, Credentials, Disconnect, Event, Http, HttpError, HttpResponse, Options,
    Parts, Tap, UreqHttp,
};
use serde_json::{Value, json};

const MAX_SECONDS: u64 = 900;
const MAX_BYTES: u64 = 200 << 20;
const KEEP_COMPRESSED: usize = 50;
/// 带登录时凭据文件的路径。
const CREDENTIALS_ENV: &str = "LIVE_BILI_RECORD_CREDENTIALS";
/// 凭据文件读不出、不是 `{"cookies": {名字: 值}}`。
const UNREADABLE: &str = "credentials_unreadable";
/// 凭据不齐全。
const INCOMPLETE: &str = "credentials_incomplete";

type Res<T> = Result<T, Box<dyn std::error::Error>>;

struct Budget {
    used: AtomicU64,
    full: AtomicBool,
}

impl Budget {
    fn take(&self, n: usize) -> bool {
        let n = u64::try_from(n).unwrap_or(u64::MAX);
        if self.used.fetch_add(n, Ordering::SeqCst) + n > MAX_BYTES {
            self.full.store(true, Ordering::SeqCst);
            return false;
        }
        true
    }
}

struct FileTap {
    messages: BufWriter<File>,
    compressed: BufWriter<File>,
    kept: usize,
    budget: Arc<Budget>,
}

impl Tap for FileTap {
    fn compressed(&mut self, raw: &[u8]) {
        if self.kept >= KEEP_COMPRESSED {
            return;
        }
        let mut line = String::with_capacity(raw.len() * 2 + 1);
        for b in raw {
            let _ = write!(line, "{b:02x}");
        }
        line.push('\n');
        if self.budget.take(line.len()) {
            self.kept += 1;
            let _ = self.compressed.write_all(line.as_bytes());
            let _ = self.compressed.flush();
        }
    }

    fn packet(&mut self, op: u32, body: &[u8], unix_ms: i64) {
        let body = match op {
            3 => serde_json::json!(
                body.get(..4)
                    .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
            ),
            _ => serde_json::from_slice(body).unwrap_or_else(
                |_| serde_json::json!({ "_not_json": String::from_utf8_lossy(body) }),
            ),
        };
        let line = format!(
            "{}\n",
            serde_json::json!({ "t": unix_ms, "op": op, "body": body })
        );
        if self.budget.take(line.len()) {
            let _ = self.messages.write_all(line.as_bytes());
        }
    }
}

/// 照 `{"cookies": {名字: 值}}` 读凭据，别的字段不看（值不是字符串的那一项不要）。出错只交原因码。
fn parse_credentials(text: &str) -> Result<Credentials, &'static str> {
    let value: Value = serde_json::from_str(text).map_err(|_| UNREADABLE)?;
    let cookies = value
        .get("cookies")
        .and_then(Value::as_object)
        .ok_or(UNREADABLE)?;
    let pairs = cookies
        .iter()
        .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_string())));
    let credentials = Credentials::from_pairs(pairs, None);
    if credentials.is_complete() {
        Ok(credentials)
    } else {
        Err(INCOMPLETE)
    }
}

/// 环境变量给了凭据文件就读它；没给是匿名（`None`）。
fn credentials_from_env() -> Result<Option<Credentials>, &'static str> {
    let Some(path) = std::env::var_os(CREDENTIALS_ENV) else {
        return Ok(None);
    };
    let text = std::fs::read_to_string(path).map_err(|_| UNREADABLE)?;
    parse_credentials(&text).map(Some)
}

/// 凭据有错就在发任何网络请求以前以非零退出，只印原因码。
fn credentials_or_exit() -> Option<Credentials> {
    match credentials_from_env() {
        Ok(credentials) => credentials,
        Err(code) => {
            eprintln!("{code}");
            std::process::exit(2);
        }
    }
}

/// 一个接口调用记成的一份 JSON。`keep_body` 是匿名：存交回的正文；带登录时只存正文最外层的 `code`。
fn http_record(url: &str, resp: &Result<HttpResponse, HttpError>, keep_body: bool) -> Value {
    let path = url.split('?').next().unwrap_or_default();
    match resp {
        Ok(r) => {
            let mut record = json!({
                "path": path,
                "status": r.status,
                "set_cookie_names": r.set_cookies.iter()
                    .filter_map(|c| c.split('=').next()).collect::<Vec<_>>(),
            });
            let body = serde_json::from_slice::<Value>(&r.body);
            if keep_body {
                record["body"] = body.unwrap_or_else(|_| json!(String::from_utf8_lossy(&r.body)));
            } else {
                record["code"] = body
                    .ok()
                    .and_then(|v| v.get("code").cloned())
                    .unwrap_or(Value::Null);
            }
            record
        }
        Err(e) => json!({ "path": path, "error": e.0 }),
    }
}

/// 把每个接口调用记下来（[`http_record`]），核对路径和字段用。
struct LoggingHttp {
    inner: UreqHttp,
    dir: PathBuf,
    seq: Mutex<u32>,
    keep_body: bool,
}

impl Http for LoggingHttp {
    fn get(&self, url: &str, headers: &[(String, String)]) -> Result<HttpResponse, HttpError> {
        let resp = self.inner.get(url, headers);
        let mut seq = self
            .seq
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *seq += 1;
        let record = http_record(url, &resp, self.keep_body);
        let _ = std::fs::write(
            self.dir.join(format!("http-{:02}.json", *seq)),
            record.to_string(),
        );
        resp
    }
}

fn event_kind(e: &Event) -> &'static str {
    match e {
        Event::Chat(c) if c.emoticon => "弹幕（表情）",
        Event::Chat(_) => "弹幕",
        Event::Gift(g) if g.paid => "礼物（付费）",
        Event::Gift(_) => "礼物（免费）",
        Event::SuperChat(_) => "醒目留言",
        Event::Membership(_) => "上舰",
        Event::Enter(_) => "进场",
        Event::Follow(_) => "关注",
        Event::Share(_) => "分享",
        Event::LiveStart => "开播",
        Event::LiveEnd => "下播",
        Event::Count { .. } => "数值",
        Event::Connection(_) => "连接状态",
    }
}

fn stop_note(full: bool, refused: bool) -> &'static str {
    if full {
        "（到 200 MB 提前停）"
    } else if refused {
        "（被拒或者连不上，提前停）"
    } else {
        ""
    }
}

fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().collect();
    let [_, room, secs, out] = args.as_slice() else {
        return Err("用法：record <房间号> <秒数，最多 900> <输出目录>".into());
    };
    let room: u64 = room.parse()?;
    let secs: u64 = secs.parse()?;
    if secs == 0 || secs > MAX_SECONDS {
        return Err(format!("秒数要在 1 到 {MAX_SECONDS} 之间").into());
    }
    let credentials = credentials_or_exit();
    let logged_in = credentials.is_some();
    let out = Path::new(out);
    std::fs::create_dir_all(out)?;
    let budget = Arc::new(Budget {
        used: AtomicU64::new(0),
        full: AtomicBool::new(false),
    });
    let tap = FileTap {
        messages: BufWriter::new(File::create(out.join("messages.jsonl"))?),
        compressed: BufWriter::new(File::create(out.join("compressed.hex"))?),
        kept: 0,
        budget: budget.clone(),
    };
    let mut parts = Parts::real();
    parts.http = Arc::new(LoggingHttp {
        inner: UreqHttp::new(),
        dir: out.to_path_buf(),
        seq: Mutex::new(0),
        keep_body: !logged_in,
    });
    let mut options = Options::new(room);
    options.credentials = credentials;
    let client = Client::start(options, parts, Some(Box::new(tap)))?;
    let deadline = Instant::now() + Duration::from_secs(secs);
    let mut kinds: BTreeMap<&str, u64> = BTreeMap::new();
    let mut connection_log = Vec::new();
    let mut ever_connected = false;
    let mut refused = false;
    while Instant::now() < deadline && !budget.full.load(Ordering::SeqCst) && !refused {
        if let Some(e) = client.recv(Duration::from_millis(500)) {
            *kinds.entry(event_kind(&e)).or_default() += 1;
            if let Event::Connection(c) = &e {
                connection_log.push(format!("{c:?}"));
                eprintln!("{c:?}");
                match c {
                    Connection::Connected { .. } => ever_connected = true,
                    // 对平台克制：被拒、被限流，或者第一次就连不上，都马上停，不让它按退避一直重试。
                    Connection::Disconnected { reason, .. } => {
                        refused = !ever_connected
                            || matches!(
                                reason,
                                Disconnect::Api { .. } | Disconnect::AuthRejected(_)
                            );
                    }
                }
            }
        }
    }
    let stats = client.stats();
    let full = budget.full.load(Ordering::SeqCst);
    client.stop();
    let mut s = String::new();
    let note = stop_note(full, refused);
    let _ = writeln!(s, "房间 {room}，录了 {secs} 秒{note}");
    let _ = writeln!(s, "登录：{}", if logged_in { "带登录" } else { "匿名" });
    let _ = writeln!(
        s,
        "帧 {}，包（版本 0/1/2/3）{:?}",
        stats.frames, stats.packets_by_ver
    );
    let _ = writeln!(
        s,
        "丢：坏帧 {}，超长 {}，解压失败 {}，解压过大 {}，太深 {}，版本不认识 {}，非 JSON {}",
        stats.bad_frames,
        stats.oversize,
        stats.inflate_failed,
        stats.inflate_too_large,
        stats.too_deep,
        stats.unknown_ver,
        stats.bad_json
    );
    let _ = writeln!(
        s,
        "连上 {} 次，断开 {} 次；通道丢普通事件 {}，丢不能丢的 {}",
        stats.connects, stats.disconnects, stats.events_dropped, stats.kept_events_dropped
    );
    s.push_str("每种命令：\n");
    for (k, v) in &stats.commands.counts {
        let _ = writeln!(s, "  {k} {v}");
    }
    let _ = writeln!(s, "不认识的命令：{:?}", stats.unknown.counts);
    let _ = writeln!(s, "解析失败：{:?}", stats.failed.counts);
    let _ = writeln!(s, "交出的事件：{kinds:?}");
    let _ = writeln!(s, "连接记录：{connection_log:?}");
    print!("{s}");
    std::fs::write(out.join("summary.txt"), s)?;
    Ok(())
}

#[cfg(test)]
#[path = "record/tests.rs"]
mod tests;
