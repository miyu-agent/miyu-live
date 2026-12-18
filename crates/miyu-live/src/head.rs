//! 人敲的命令（`miyu live …`）连核心（核心 `docs/zh/reference/connection.md`「本机的头」）：数据根的 `run/socket`
//! 里是套接字的路径（Windows 是命名管道的名字），`run/token` 里是本机令牌；握手以后经 `package.call` 找到在跑的那个
//! 进程去办，命令自己不读配置、不连平台。写法同语音仓库的 `voice-common` 的 `client.rs`（这个仓库不依赖语音仓库的
//! crate，所以照着写一份）。

use std::io::{BufRead, BufReader, Write};
use std::path::Path;

use serde_json::{Value, json};

/// 连接的两头：读回应、写请求。
type Pipe = (Box<dyn BufRead>, Box<dyn Write>);

/// 连着的核心。
pub struct Head {
    reader: Box<dyn BufRead>,
    writer: Box<dyn Write>,
    next: u64,
    prefix: String,
}

impl Head {
    /// 照数据根 `home` 连上、握手。`locale` 是终端的语言（核心照它挑给人看的字的语言）。
    ///
    /// # Errors
    ///
    /// 核心没在跑、读不到套接字或令牌、握手被拒。
    pub fn connect(home: &Path, kind: &str, locale: Option<&str>) -> Result<Head, String> {
        let unreachable =
            |why: String| format!("Cannot reach the Miyu core ({why}). Is it running?");
        let address = std::fs::read_to_string(home.join("run/socket"))
            .map_err(|error| unreachable(format!("run/socket: {error}")))?;
        let token = std::fs::read_to_string(home.join("run/token"))
            .map_err(|error| unreachable(format!("run/token: {error}")))?;
        let (reader, writer) = open(address.trim()).map_err(unreachable)?;
        let mut head = Head {
            reader,
            writer,
            next: 0,
            prefix: format!("{kind}-{}-", std::process::id()),
        };
        let mut hello = json!({"protocol": [1, 1], "head": {"kind": kind, "version": env!("CARGO_PKG_VERSION")},
                               "token": token.trim()});
        if let Some(locale) = locale {
            hello["locale"] = locale.into();
        }
        head.call("hello", &hello)?;
        Ok(head)
    }

    /// 发一个请求、等它的回应（推送跳过）；被拒的交回原因码和那一句。
    ///
    /// # Errors
    ///
    /// 核心拒了，或者连接断了。
    pub fn call(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        self.next += 1;
        let id = format!("{}{}", self.prefix, self.next);
        let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(self.writer, "{line}")
            .and_then(|()| self.writer.flush())
            .map_err(|error| format!("The core connection broke: {error}."))?;
        loop {
            let mut answer = String::new();
            if self
                .reader
                .read_line(&mut answer)
                .map_err(|error| error.to_string())?
                == 0
            {
                return Err("The core closed the connection.".to_string());
            }
            let Ok(answer) = serde_json::from_str::<Value>(&answer) else {
                continue;
            };
            if answer["id"] != id {
                continue;
            }
            if let Some(error) = answer.get("error") {
                return Err(reason(error));
            }
            return Ok(answer["result"].clone());
        }
    }
}

#[cfg(unix)]
fn open(address: &str) -> Result<Pipe, String> {
    let stream =
        std::os::unix::net::UnixStream::connect(address).map_err(|error| error.to_string())?;
    let reader = stream.try_clone().map_err(|error| error.to_string())?;
    Ok((Box::new(BufReader::new(reader)), Box::new(stream)))
}

#[cfg(windows)]
fn open(address: &str) -> Result<Pipe, String> {
    // 命名管道照文件打开就是一条双向的连接。
    let pipe = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(address)
        .map_err(|error| error.to_string())?;
    let reader = pipe.try_clone().map_err(|error| error.to_string())?;
    Ok((Box::new(BufReader::new(reader)), Box::new(pipe)))
}

/// 出错时给人看的那一句。方法自己写的（已经照语言挑好的）经核心转成 `method_failed` 以后在 `data.message` 里，
/// 外面的 `message` 是核心那句笼统的「方法执行失败」；所以先取里面的，没有才取外面的。
fn reason(error: &Value) -> String {
    error["data"]["message"]
        .as_str()
        .filter(|message| !message.is_empty())
        .or_else(|| error["message"].as_str())
        .unwrap_or_default()
        .to_string()
}

#[cfg(test)]
mod tests;
