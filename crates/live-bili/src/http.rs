//! HTTP 隔在 [`Http`] 后面，测试里换成假的。真实现用 `ureq`（rustls）。

use std::collections::BTreeMap;
use std::fmt;
use std::fmt::Write as _;
use std::time::Duration;

/// 和原型、推流脚本一样的普通浏览器 UA。
pub const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36 Edg/143.0.0.0";

/// 一次 GET 的结果。
#[derive(Clone, Default)]
pub struct HttpResponse {
    /// HTTP 状态码。
    pub status: u16,
    /// 响应头里每一条 `Set-Cookie` 的原文。
    pub set_cookies: Vec<String>,
    /// 正文（已解开 gzip）。
    pub body: Vec<u8>,
}

impl fmt::Debug for HttpResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpResponse")
            .field("status", &self.status)
            .field("set_cookies", &self.set_cookies.len())
            .field("body_len", &self.body.len())
            .finish()
    }
}

/// 请求没发出去或者没收全（不含 HTTP 状态码，状态码在 [`HttpResponse`] 里）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpError(pub String);

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for HttpError {}

/// 发一次 GET。
pub trait Http: Send + Sync {
    /// GET `url`，带上 `headers`。
    ///
    /// # Errors
    /// 网络不通、超时、正文太大。
    fn get(&self, url: &str, headers: &[(String, String)]) -> Result<HttpResponse, HttpError>;
}

/// 正文最多读这么多。
const BODY_LIMIT: u64 = 4 << 20;

/// 用 `ureq` 的真实现。
pub struct UreqHttp {
    agent: ureq::Agent,
}

impl UreqHttp {
    /// 每个请求最多 15 秒。HTTP 的错误状态码照常交回，不当成错。
    #[must_use]
    pub fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(15)))
            .build();
        Self {
            agent: ureq::Agent::new_with_config(config),
        }
    }
}

impl Default for UreqHttp {
    fn default() -> Self {
        Self::new()
    }
}

impl Http for UreqHttp {
    fn get(&self, url: &str, headers: &[(String, String)]) -> Result<HttpResponse, HttpError> {
        let mut req = self.agent.get(url);
        for (k, v) in headers {
            req = req.header(k.as_str(), v.as_str());
        }
        let mut resp = req.call().map_err(|e| HttpError(e.to_string()))?;
        let status = resp.status().as_u16();
        let set_cookies = resp
            .headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|v| v.to_str().ok().map(str::to_string))
            .collect();
        let body = resp
            .body_mut()
            .with_config()
            .limit(BODY_LIMIT)
            .read_to_vec()
            .map_err(|e| HttpError(e.to_string()))?;
        Ok(HttpResponse {
            status,
            set_cookies,
            body,
        })
    }
}

/// Cookie。调试输出只打印有哪几项，不打印值。
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Cookies(pub BTreeMap<String, String>);

impl fmt::Debug for Cookies {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.0.keys()).finish()
    }
}

impl Cookies {
    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    pub(crate) fn set(&mut self, name: &str, value: &str) {
        self.0.insert(name.to_string(), value.to_string());
    }

    /// 收下响应里的 `Set-Cookie`；值是空、`deleted`、`null` 的不收。
    pub(crate) fn absorb(&mut self, set_cookies: &[String]) {
        for raw in set_cookies {
            let first = raw.split(';').next().unwrap_or_default();
            let Some((name, value)) = first.split_once('=') else {
                continue;
            };
            let (name, value) = (name.trim(), value.trim());
            if name.is_empty()
                || value.is_empty()
                || value.eq_ignore_ascii_case("deleted")
                || value.eq_ignore_ascii_case("null")
            {
                continue;
            }
            self.set(name, value);
        }
    }

    /// `Cookie` 请求头的值；没有 Cookie 时交回 `None`。
    pub(crate) fn header(&self) -> Option<String> {
        if self.0.is_empty() {
            return None;
        }
        let parts: Vec<String> = self.0.iter().map(|(k, v)| format!("{k}={v}")).collect();
        Some(parts.join("; "))
    }
}

/// 按 RFC 3986 编码：字母、数字、`-_.~` 原样，别的按字节写成 `%XX`。
pub(crate) fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// 把参数拼成查询串（不排序）。
pub(crate) fn query(params: &[(String, String)]) -> String {
    let parts: Vec<String> = params
        .iter()
        .map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v)))
        .collect();
    parts.join("&")
}

/// 解 `%XX` 和 `+`，解不了的原样留着。
pub(crate) fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%'
            && let Some(hex) = s.get(i + 1..i + 3)
            && let Ok(v) = u8::from_str_radix(hex, 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(if b == b'+' { b' ' } else { b });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// 取地址里查询串的一个参数。
pub(crate) fn query_param(url: &str, name: &str) -> Option<String> {
    let q = url.split_once('?')?.1;
    let q = q.split('#').next().unwrap_or_default();
    q.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (percent_decode(k) == name).then(|| percent_decode(v))
    })
}

#[cfg(test)]
mod tests;
