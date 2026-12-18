//! 扫码登录（施工 LV-10 第三节丁），两步走，做法同项目主人现在用的推流脚本：
//!
//! 1. 没有等着的二维码：已经登录并且还有效的交回 `already_logged_in`；不然取一张，画成 PNG 存进状态目录，交回路径，
//!    状态 `pending`。不在这一次调用里等。
//! 2. 有等着的二维码：查一次。还没扫 `waiting`，扫了没确认 `scanned`；成功就存凭据、删掉图片，交回 `success` 和昵称；
//!    过期了就换一张新的，交回 `pending`。
//!
//! 平台的几个调用隔在 [`Passport`] 后面，凭据存在哪隔在 [`Vault`] 后面，测试里都换成假的。凭据不进日志、报错、
//! [`Answer`]。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use live_bili::Credentials;
use live_bili::login::{LoginError, PollStatus, QrLogin};
use serde_json::{Value, json};

use crate::clock::Clock;

/// 二维码多久过期：B 站是 180 秒。
pub const QR_TTL_MS: u64 = 180_000;
/// 二维码图片的文件名。
pub const QR_FILE: &str = "login-qr.png";

/// 平台的几个调用。
pub trait Passport: Send + Sync {
    /// 取一张二维码。
    ///
    /// # Errors
    ///
    /// 平台、网络的错。
    fn start(&self) -> Result<QrLogin, LoginError>;
    /// 查一次扫码的结果。
    ///
    /// # Errors
    ///
    /// 平台、网络的错。
    fn poll(&self, key: &str) -> Result<PollStatus, LoginError>;
    /// 凭据还有效的交回昵称，失效的交回 `None`。
    ///
    /// # Errors
    ///
    /// 平台、网络的错。
    fn who(&self, credentials: &Credentials) -> Result<Option<String>, LoginError>;
}

/// 凭据存在哪。
pub trait Vault: Send + Sync {
    /// 现在的凭据。
    fn load(&self) -> Option<Credentials>;
    /// 存下。
    ///
    /// # Errors
    ///
    /// 存不了：为什么（不带凭据的值）。
    fn save(&self, credentials: &Credentials) -> Result<(), String>;
    /// 删掉；本来就没有也算成功。
    ///
    /// # Errors
    ///
    /// 删不了：为什么。
    fn delete(&self) -> Result<(), String>;
    /// 最近一次读的时候存着的凭据读不出、格式不对（当作没有登录，`status` 写明）。
    fn unreadable(&self) -> bool {
        false
    }
}

/// 一次调用的结果，照施工单丙节工具结果的形状。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// `pending`、`waiting`、`scanned`、`success`、`already_logged_in`（过期了换一张新的，交回 `pending`）。
    pub status: &'static str,
    /// 二维码图片的路径。
    pub qr_image: Option<PathBuf>,
    /// 二维码还剩几秒。
    pub expires_in: Option<u64>,
    /// 昵称。
    pub user: Option<String>,
    /// 二维码里的地址（只给命令行画字符画，不进工具结果）。
    pub qr_text: Option<String>,
}

impl Answer {
    fn bare(status: &'static str) -> Answer {
        Answer {
            status,
            qr_image: None,
            expires_in: None,
            user: None,
            qr_text: None,
        }
    }

    /// 工具结果：`{"status", "qr_image", "expires_in", "user"}`，没有的字段不写。
    #[must_use]
    pub fn tool_json(&self) -> Value {
        let mut out = json!({"status": self.status});
        if let Some(path) = &self.qr_image {
            out["qr_image"] = path.to_string_lossy().into();
        }
        if let Some(seconds) = self.expires_in {
            out["expires_in"] = seconds.into();
        }
        if let Some(user) = &self.user {
            out["user"] = user.clone().into();
        }
        out
    }
}

/// 登录出的错：给人看的原因码和平台的说明（不带凭据）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    /// 原因码：`network`、`platform`、`format`、`incomplete`、`io`、`vault`。
    pub code: &'static str,
    /// 说明（平台、系统给的原话）。
    pub message: String,
}

fn failed(error: LoginError) -> Failed {
    let (code, message) = match error {
        LoginError::Network(message) => ("network", message),
        LoginError::Api { code, message } => ("platform", format!("{code}: {message}")),
        LoginError::Format(message) => ("format", message),
        LoginError::Incomplete => ("incomplete", String::new()),
    };
    Failed { code, message }
}

struct Pending {
    key: String,
    started: u64,
}

/// 登录的状态：等着的二维码、最近知道的昵称。
pub struct Login {
    passport: Arc<dyn Passport>,
    vault: Arc<dyn Vault>,
    clock: Arc<dyn Clock>,
    dir: Option<PathBuf>,
    pending: Option<Pending>,
    user: Option<String>,
}

impl Login {
    /// 图片存进 `dir`（这个包的状态目录）。
    #[must_use]
    pub fn new(
        passport: Arc<dyn Passport>,
        vault: Arc<dyn Vault>,
        clock: Arc<dyn Clock>,
        dir: Option<&Path>,
    ) -> Login {
        Login {
            passport,
            vault,
            clock,
            dir: dir.map(Path::to_path_buf),
            pending: None,
            user: None,
        }
    }

    /// 最近知道的昵称（登录成功、查过登录态以后才有）。
    #[must_use]
    pub fn user(&self) -> Option<&str> {
        self.user.as_deref()
    }

    /// 记下查到的昵称（`on` 查登录态时用）。
    pub fn set_user(&mut self, user: Option<String>) {
        self.user = user;
    }

    /// 走一步。
    ///
    /// # Errors
    ///
    /// 平台、网络、写图片、存凭据的错。
    pub fn step(&mut self) -> Result<Answer, Failed> {
        let Some(pending) = &self.pending else {
            if let Some(credentials) = self.vault.load()
                && let Some(user) = self.passport.who(&credentials).map_err(failed)?
            {
                self.user = Some(user.clone());
                return Ok(Answer {
                    user: Some(user),
                    ..Answer::bare("already_logged_in")
                });
            }
            return self.fresh();
        };
        let key = pending.key.clone();
        let started = pending.started;
        match self.passport.poll(&key).map_err(failed)? {
            PollStatus::Waiting => Ok(self.waiting("waiting", started)),
            PollStatus::Scanned => Ok(self.waiting("scanned", started)),
            PollStatus::Expired => self.fresh(),
            PollStatus::Success(credentials) => {
                self.vault.save(&credentials).map_err(|message| Failed {
                    code: "vault",
                    message,
                })?;
                self.forget();
                // 昵称查不到不算失败：凭据已经存下了。
                self.user = self.passport.who(&credentials).ok().flatten();
                Ok(Answer {
                    user: self.user.clone(),
                    ..Answer::bare("success")
                })
            }
        }
    }

    /// 删掉凭据、丢掉等着的二维码。
    ///
    /// # Errors
    ///
    /// 删不了。
    pub fn logout(&mut self) -> Result<(), Failed> {
        self.forget();
        self.user = None;
        self.vault.delete().map_err(|message| Failed {
            code: "vault",
            message,
        })
    }

    fn image(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|dir| dir.join(QR_FILE))
    }

    fn forget(&mut self) {
        self.pending = None;
        if let Some(path) = self.image() {
            let _ = std::fs::remove_file(path);
        }
    }

    fn waiting(&self, status: &'static str, started: u64) -> Answer {
        let left = (started + QR_TTL_MS).saturating_sub(self.clock.now_ms());
        Answer {
            qr_image: self.image(),
            expires_in: Some(left / 1000),
            ..Answer::bare(status)
        }
    }

    /// 取一张新的二维码，存成图片。
    fn fresh(&mut self) -> Result<Answer, Failed> {
        let qr = self.passport.start().map_err(failed)?;
        let path = self.image().ok_or_else(|| Failed {
            code: "io",
            message: "no state folder".to_string(),
        })?;
        std::fs::write(&path, &qr.png).map_err(|error| Failed {
            code: "io",
            message: error.to_string(),
        })?;
        self.pending = Some(Pending {
            key: qr.key,
            started: self.clock.now_ms(),
        });
        Ok(Answer {
            qr_image: Some(path),
            expires_in: Some(QR_TTL_MS / 1000),
            qr_text: Some(qr.url),
            ..Answer::bare("pending")
        })
    }
}

#[cfg(test)]
mod tests;
