//! 登录的两样真实现：平台（[`BiliPassport`]，测试的假直播间里换成 [`OfflinePassport`]，不发网络请求）和凭据存放
//! （[`FileVault`]）。
//!
//! 凭据存成这个包的状态目录里的 `credentials.json`（施工 LV-10 第三节丁第 6 条）：核心规定 `secret.set`、
//! `secret.delete` 只给人调，扩展扫码以后存不进密钥。写的时候先写同目录的临时文件再改名；Unix 上临时文件建的时候
//! 就是 0600。读不出、格式不对的当作没有登录，记一笔给 `status` 说，文件的内容不进日志和报错。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use live_bili::login::{self, LoginError, PollStatus, QrLogin};
use live_bili::{Credentials, Http, UreqHttp};
use serde_json::{Map, Value};

use crate::login::{Passport, Vault};

/// 真的平台：B 站的扫码登录接口。
pub struct BiliPassport {
    http: Arc<dyn Http>,
}

impl Default for BiliPassport {
    fn default() -> BiliPassport {
        BiliPassport {
            http: Arc::new(UreqHttp::new()),
        }
    }
}

impl Passport for BiliPassport {
    fn start(&self) -> Result<QrLogin, LoginError> {
        login::start(self.http.as_ref())
    }

    fn poll(&self, key: &str) -> Result<PollStatus, LoginError> {
        login::poll(self.http.as_ref(), key)
    }

    fn who(&self, credentials: &Credentials) -> Result<Option<String>, LoginError> {
        Ok(login::who(Arc::clone(&self.http), credentials)?.map(|(_, name)| name))
    }
}

/// 测试的假直播间（`MIYU_LIVE_TEST_FEED`）：程序不发任何网络请求，登录一律回「不联网」。
pub struct OfflinePassport;

fn offline() -> LoginError {
    LoginError::Network("MIYU_LIVE_TEST_FEED is set: no network requests".to_string())
}

impl Passport for OfflinePassport {
    fn start(&self) -> Result<QrLogin, LoginError> {
        Err(offline())
    }

    fn poll(&self, _key: &str) -> Result<PollStatus, LoginError> {
        Err(offline())
    }

    fn who(&self, _credentials: &Credentials) -> Result<Option<String>, LoginError> {
        Err(offline())
    }
}

/// 凭据文件的名字。
pub const FILE: &str = "credentials.json";

/// 存的写法：`{"cookies": {名字: 值}, "refresh_token": 令牌或 null}` 的紧凑 JSON（会带出凭据的值，只写进凭据文件）。
#[must_use]
pub fn encode(credentials: &Credentials) -> String {
    let cookies: Map<String, Value> = credentials
        .pairs()
        .into_iter()
        .map(|(name, value)| (name, Value::String(value)))
        .collect();
    serde_json::json!({"cookies": cookies, "refresh_token": credentials.refresh_token()})
        .to_string()
}

/// 解析存的写法；不齐全、读不懂的是 `None`。
#[must_use]
pub fn decode(text: &str) -> Option<Credentials> {
    let value: Value = serde_json::from_str(text).ok()?;
    let cookies = value["cookies"].as_object()?;
    let pairs = cookies
        .iter()
        .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_string())));
    let refresh = value["refresh_token"].as_str().map(str::to_string);
    let credentials = Credentials::from_pairs(pairs, refresh);
    credentials.is_complete().then_some(credentials)
}

/// 凭据存在状态目录的 `credentials.json`。没有状态目录时存不了（`save` 报错），读出来是没有登录。
pub struct FileVault {
    path: Option<PathBuf>,
    /// 最近一次读的时候文件在，但是读不出、格式不对。
    unreadable: AtomicBool,
}

impl FileVault {
    /// 存进 `dir`（这个包的状态目录）。
    #[must_use]
    pub fn new(dir: Option<&Path>) -> FileVault {
        FileVault {
            path: dir.map(|dir| dir.join(FILE)),
            unreadable: AtomicBool::new(false),
        }
    }
}

/// 建临时文件：Unix 上建的时候就是 0600（不是写完再改）。
fn create(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

impl Vault for FileVault {
    fn load(&self) -> Option<Credentials> {
        let path = self.path.as_ref()?;
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => {
                let missing = error.kind() == std::io::ErrorKind::NotFound;
                self.unreadable.store(!missing, Ordering::SeqCst);
                return None;
            }
        };
        let credentials = decode(&text);
        self.unreadable
            .store(credentials.is_none(), Ordering::SeqCst);
        credentials
    }

    fn save(&self, credentials: &Credentials) -> Result<(), String> {
        let path = self.path.as_ref().ok_or("no state folder")?;
        let mut temp = path.as_os_str().to_owned();
        temp.push(".tmp");
        let temp = PathBuf::from(temp);
        // 上一次没写完留下的临时文件先删掉：`create_new` 才能照 0600 新建。
        let _ = std::fs::remove_file(&temp);
        let written = create(&temp).and_then(|mut file| {
            file.write_all(encode(credentials).as_bytes())?;
            file.sync_all()
        });
        let saved = written.and_then(|()| std::fs::rename(&temp, path));
        if let Err(error) = saved {
            let _ = std::fs::remove_file(&temp);
            return Err(format!("{FILE}: {}", error.kind()));
        }
        self.unreadable.store(false, Ordering::SeqCst);
        Ok(())
    }

    fn delete(&self) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        self.unreadable.store(false, Ordering::SeqCst);
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("{FILE}: {}", error.kind())),
        }
    }

    fn unreadable(&self) -> bool {
        self.unreadable.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests;
