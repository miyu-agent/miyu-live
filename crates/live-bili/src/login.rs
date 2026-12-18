//! 扫码登录。做法同推流脚本：[`start`] 交出二维码图片就返回，[`poll`] 才查扫没扫。
//! 调用没结束，AI 拿不到图，也就没法给人看，所以不在一次调用里等人扫。
//!
//! 凭据存到哪里是上层的事（核心的密钥存放），这个库不写文件。

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use serde_json::Value;

use crate::api::{ApiError, ApiSession};
use crate::clock::SystemClock;
use crate::http::{Cookies, Http, USER_AGENT, percent_encode, query_param};

const PASSPORT: &str = "https://passport.bilibili.com";

/// 登录凭据：几项 Cookie 和续期用的令牌。
///
/// 调试输出、显示输出都只打印有哪几项，不打印值。
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Credentials {
    cookies: BTreeMap<String, String>,
    refresh_token: Option<String>,
}

/// 凭据里一定要有的几项。
pub const REQUIRED: [&str; 3] = ["SESSDATA", "bili_jct", "DedeUserID"];

/// 从跳转地址里补的几项（同推流脚本）。
const FROM_URL: [&str; 5] = [
    "SESSDATA",
    "bili_jct",
    "DedeUserID",
    "DedeUserID__ckMd5",
    "sid",
];

impl Credentials {
    /// 从（名字，值）组装，上层从密钥存放里读出来时用。
    #[must_use]
    pub fn from_pairs<I, K, V>(pairs: I, refresh_token: Option<String>) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        Self {
            cookies: pairs
                .into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
            refresh_token,
        }
    }

    /// 全部的（名字，值），上层存进密钥存放时用。
    #[must_use]
    pub fn pairs(&self) -> Vec<(String, String)> {
        self.cookies
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    /// 续期用的令牌。
    #[must_use]
    pub fn refresh_token(&self) -> Option<&str> {
        self.refresh_token.as_deref()
    }

    /// 一定要有的几项都在。
    #[must_use]
    pub fn is_complete(&self) -> bool {
        REQUIRED
            .iter()
            .all(|k| self.cookies.get(*k).is_some_and(|v| !v.is_empty()))
    }

    /// 登录的用户编号；取不到是 0。
    #[must_use]
    pub fn user_id(&self) -> u64 {
        self.cookies
            .get("DedeUserID")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    }

    pub(crate) fn cookies(&self) -> Cookies {
        Cookies(self.cookies.clone())
    }

    fn names(&self) -> Vec<&str> {
        let mut n: Vec<&str> = self.cookies.keys().map(String::as_str).collect();
        if self.refresh_token.is_some() {
            n.push("refresh_token");
        }
        n
    }
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("items", &self.names())
            .finish()
    }
}

impl fmt::Display for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "credentials [{}]", self.names().join(", "))
    }
}

/// 登录出的错。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginError {
    /// 网络不通。
    Network(String),
    /// 平台交回了错误（HTTP 状态码或者 `code`）。
    Api {
        /// 错误码。
        code: i64,
        /// 说明。
        message: String,
    },
    /// 正文不是预期的样子。
    Format(String),
    /// 扫码成功，但凭据取不全。
    Incomplete,
}

impl From<ApiError> for LoginError {
    fn from(e: ApiError) -> Self {
        match e {
            ApiError::Network(m) => Self::Network(m),
            ApiError::Status(s) => Self::Api {
                code: i64::from(s),
                message: "http status".into(),
            },
            ApiError::Code { code, message } => Self::Api { code, message },
            ApiError::Format(m) => Self::Format(m),
        }
    }
}

/// 一次扫码登录：二维码图片和查结果用的钥匙。
#[derive(Clone)]
pub struct QrLogin {
    /// 查结果用的钥匙，交给 [`poll`]。
    pub key: String,
    /// 二维码里的地址。
    pub url: String,
    /// 二维码的 PNG。
    pub png: Vec<u8>,
}

impl fmt::Debug for QrLogin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QrLogin")
            .field("png_len", &self.png.len())
            .finish_non_exhaustive()
    }
}

/// 查扫码的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PollStatus {
    /// 还没扫。
    Waiting,
    /// 扫了，还没在手机上确认。
    Scanned,
    /// 二维码过期了，要重新 [`start`]。
    Expired,
    /// 成功。
    Success(Credentials),
}

fn passport_get(http: &dyn Http, path: &str) -> Result<(Value, Vec<String>), LoginError> {
    let url = format!("{PASSPORT}{path}");
    let headers = vec![
        (
            "accept".to_string(),
            "application/json, text/plain, */*".to_string(),
        ),
        ("user-agent".to_string(), USER_AGENT.to_string()),
        ("origin".to_string(), PASSPORT.to_string()),
        ("referer".to_string(), format!("{PASSPORT}/")),
    ];
    let resp = http
        .get(&url, &headers)
        .map_err(|e| LoginError::Network(e.0))?;
    if !(200..300).contains(&resp.status) {
        return Err(LoginError::Api {
            code: i64::from(resp.status),
            message: "http status".into(),
        });
    }
    let v: Value =
        serde_json::from_slice(&resp.body).map_err(|e| LoginError::Format(e.to_string()))?;
    match v.get("code").and_then(Value::as_i64) {
        Some(0) => Ok((v, resp.set_cookies)),
        Some(code) => Err(LoginError::Api {
            code,
            message: v
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        }),
        None => Err(LoginError::Format("no code".into())),
    }
}

/// 取二维码的地址和钥匙，把地址画成 PNG。
///
/// # Errors
/// 网络、平台的错误，或者画不出图。
pub fn start(http: &dyn Http) -> Result<QrLogin, LoginError> {
    let (v, _) = passport_get(http, "/x/passport-login/web/qrcode/generate")?;
    let url = v
        .pointer("/data/url")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let key = v
        .pointer("/data/qrcode_key")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let (Some(url), Some(key)) = (url, key) else {
        return Err(LoginError::Format("generate: no url/qrcode_key".into()));
    };
    let png = crate::qr::qr_png(url).map_err(LoginError::Format)?;
    Ok(QrLogin {
        key: key.to_string(),
        url: url.to_string(),
        png,
    })
}

/// 查一次扫码的结果。成功时从 `Set-Cookie` 取凭据，取不全的再从跳转地址的参数里补。
///
/// # Errors
/// 网络、平台的错误；扫码成功但凭据取不全是 [`LoginError::Incomplete`]。
pub fn poll(http: &dyn Http, key: &str) -> Result<PollStatus, LoginError> {
    let path = format!(
        "/x/passport-login/web/qrcode/poll?qrcode_key={}",
        percent_encode(key)
    );
    let (v, set_cookies) = passport_get(http, &path)?;
    let code = v.pointer("/data/code").and_then(Value::as_i64);
    match code {
        Some(86101) => Ok(PollStatus::Waiting),
        Some(86090) => Ok(PollStatus::Scanned),
        Some(86038) => Ok(PollStatus::Expired),
        Some(0) => {
            let mut jar = Cookies::default();
            jar.absorb(&set_cookies);
            let jump = v
                .pointer("/data/url")
                .and_then(Value::as_str)
                .unwrap_or_default();
            for name in FROM_URL {
                if jar.get(name).is_none()
                    && let Some(val) = query_param(jump, name).filter(|s| !s.is_empty())
                {
                    jar.set(name, &val);
                }
            }
            let refresh = v
                .pointer("/data/refresh_token")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let creds = Credentials {
                cookies: jar.0,
                refresh_token: refresh,
            };
            if creds.is_complete() {
                Ok(PollStatus::Success(creds))
            } else {
                Err(LoginError::Incomplete)
            }
        }
        Some(other) => Err(LoginError::Api {
            code: other,
            message: v
                .pointer("/data/message")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        }),
        None => Err(LoginError::Format("poll: no data.code".into())),
    }
}

/// 查登录态是不是还有效：有效交回（用户编号，昵称），失效交回 `None`。
///
/// # Errors
/// 网络、平台的错误。
pub fn who(
    http: Arc<dyn Http>,
    credentials: &Credentials,
) -> Result<Option<(u64, String)>, LoginError> {
    let mut api = ApiSession::new(http, Arc::new(SystemClock::new()), credentials.cookies());
    Ok(api.nav_user()?)
}

#[cfg(test)]
mod tests;
