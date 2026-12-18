//! 连弹幕以前要调的几个 HTTP 接口：`buvid3`、房间、wbi 密钥、弹幕服务器。
//!
//! 路径、参数、取哪个字段在 LV-7 用真实请求核对过，见施工单第五节。

use std::sync::Arc;

use serde_json::Value;

use crate::clock::Clock;
use crate::http::{Cookies, Http, HttpResponse, USER_AGENT, percent_encode, query};

pub(crate) const MAIN_API: &str = "https://api.bilibili.com";
pub(crate) const LIVE_API: &str = "https://api.live.bilibili.com";
pub(crate) const LIVE_WEB: &str = "https://live.bilibili.com";

const MIXIN_KEY_ENC_TAB: [usize; 32] = [
    46, 47, 18, 2, 53, 8, 23, 32, 15, 50, 10, 31, 58, 3, 45, 35, 27, 43, 5, 49, 33, 9, 42, 19, 29,
    28, 14, 39, 12, 38, 41, 13,
];

/// 接口出的错。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ApiError {
    /// 请求没发出去。
    Network(String),
    /// HTTP 状态码不是 2xx。
    Status(u16),
    /// 平台交回的 `code` 不是 0。
    Code { code: i64, message: String },
    /// 正文不是预期的样子。
    Format(String),
}

/// 房间的基本信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Room {
    /// 真实房间号。
    pub id: u64,
    /// 主播的用户编号。
    pub streamer: u64,
    /// 现在在不在播（`data.live_status`：1 在播；0 没开播、2 轮播都算没在播）；没有这一格、认不得的值是 `None`。
    pub live: Option<bool>,
}

/// `live_status` 的意思：1 直播中，0 未开播，2 轮播中（主播没在播，平台放录像）。没有录到真实的样本，取值照别的读同一个
/// 接口的程序（施工 LV-64 的结果）。别的值、没有这一格的是 `None`（上层当成在播）。
fn live_of(data: &Value) -> Option<bool> {
    match data.get("live_status").and_then(Value::as_u64)? {
        1 => Some(true),
        0 | 2 => Some(false),
        _ => None,
    }
}

/// 弹幕服务器。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DanmuServer {
    pub token: String,
    /// （主机名，wss 端口）。
    pub hosts: Vec<(String, u16)>,
}

/// 一组接口调用共用的 Cookie 和 wbi 密钥。
pub(crate) struct ApiSession {
    http: Arc<dyn Http>,
    clock: Arc<dyn Clock>,
    pub cookies: Cookies,
    wbi: Option<String>,
}

/// 从图片地址取文件名去掉扩展名：`…/7cd0….png` → `7cd0…`。
fn key_of(url: &str) -> Option<String> {
    let name = url.rsplit('/').next()?;
    let stem = name.split('.').next()?;
    (!stem.is_empty()).then(|| stem.to_string())
}

pub(crate) fn mixin_key(img: &str, sub: &str) -> String {
    let raw: Vec<u8> = format!("{img}{sub}").into_bytes();
    MIXIN_KEY_ENC_TAB
        .iter()
        .filter_map(|&i| raw.get(i).copied())
        .map(char::from)
        .collect()
}

/// wbi 签名：参数排序、去掉值里的 `!'()*`、拼成查询串、接上混合密钥取 md5。
pub(crate) fn wbi_sign(params: &[(String, String)], mixin: &str) -> String {
    let mut sorted: Vec<(String, String)> = params
        .iter()
        .map(|(k, v)| {
            (
                k.clone(),
                v.chars().filter(|c| !"!'()*".contains(*c)).collect(),
            )
        })
        .collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let q: Vec<String> = sorted
        .iter()
        .map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v)))
        .collect();
    format!("{:x}", md5::compute(format!("{}{mixin}", q.join("&"))))
}

impl ApiSession {
    pub(crate) fn new(http: Arc<dyn Http>, clock: Arc<dyn Clock>, cookies: Cookies) -> Self {
        Self {
            http,
            clock,
            cookies,
            wbi: None,
        }
    }

    fn get(
        &mut self,
        base: &str,
        path: &str,
        params: &[(String, String)],
    ) -> Result<Value, ApiError> {
        let mut url = format!("{base}{path}");
        if !params.is_empty() {
            url.push('?');
            url.push_str(&query(params));
        }
        // 都照直播间网页的样子带来源：网页上这几个接口都是从直播间页面发出的。
        let origin = LIVE_WEB;
        let mut headers = vec![
            (
                "accept".to_string(),
                "application/json, text/plain, */*".to_string(),
            ),
            ("user-agent".to_string(), USER_AGENT.to_string()),
            ("origin".to_string(), origin.to_string()),
            ("referer".to_string(), format!("{origin}/")),
        ];
        if let Some(c) = self.cookies.header() {
            headers.push(("cookie".to_string(), c));
        }
        let resp: HttpResponse = self
            .http
            .get(&url, &headers)
            .map_err(|e| ApiError::Network(e.0))?;
        self.cookies.absorb(&resp.set_cookies);
        if !(200..300).contains(&resp.status) {
            return Err(ApiError::Status(resp.status));
        }
        serde_json::from_slice(&resp.body).map_err(|e| ApiError::Format(format!("{path}: {e}")))
    }

    /// 取 `data`，`code` 不是 0 就报错。
    fn get_data(
        &mut self,
        base: &str,
        path: &str,
        params: &[(String, String)],
    ) -> Result<Value, ApiError> {
        let v = self.get(base, path, params)?;
        check_code(&v)?;
        v.get("data")
            .cloned()
            .ok_or_else(|| ApiError::Format(format!("{path}: no data")))
    }

    /// 没有 `buvid3` 时取一次（匿名连接也要）。
    pub(crate) fn ensure_buvid(&mut self) -> Result<(), ApiError> {
        if self.cookies.get("buvid3").is_some() {
            return Ok(());
        }
        let data = self.get_data(MAIN_API, "/x/frontend/finger/spi", &[])?;
        for (from, to) in [("b_3", "buvid3"), ("b_4", "buvid4")] {
            if let Some(v) = data
                .get(from)
                .and_then(Value::as_str)
                .filter(|v| !v.is_empty())
            {
                self.cookies.set(to, v);
            }
        }
        if self.cookies.get("buvid3").is_none() {
            return Err(ApiError::Format("finger/spi: no b_3".into()));
        }
        Ok(())
    }

    /// 短号或者真号都行，交回真实房间号、主播的用户编号和现在在不在播。
    pub(crate) fn room(&mut self, room: u64) -> Result<Room, ApiError> {
        let params = [("room_id".to_string(), room.to_string())];
        let data = self.get_data(LIVE_API, "/room/v1/Room/get_info", &params)?;
        let id = data
            .get("room_id")
            .and_then(Value::as_u64)
            .filter(|&v| v > 0);
        let streamer = data.get("uid").and_then(Value::as_u64);
        match (id, streamer) {
            (Some(id), Some(streamer)) => Ok(Room {
                id,
                streamer,
                live: live_of(&data),
            }),
            _ => Err(ApiError::Format("get_info: no room_id/uid".into())),
        }
    }

    /// wbi 的混合密钥，取一次留着。匿名时 nav 交回 -101，但 `wbi_img` 照样给，所以不看 `code`。
    fn mixin(&mut self) -> Result<String, ApiError> {
        if let Some(k) = &self.wbi {
            return Ok(k.clone());
        }
        let v = self.get(MAIN_API, "/x/web-interface/nav", &[])?;
        let img = v
            .pointer("/data/wbi_img/img_url")
            .and_then(Value::as_str)
            .and_then(key_of);
        let sub = v
            .pointer("/data/wbi_img/sub_url")
            .and_then(Value::as_str)
            .and_then(key_of);
        let (Some(img), Some(sub)) = (img, sub) else {
            check_code(&v)?;
            return Err(ApiError::Format("nav: no wbi_img".into()));
        };
        let k = mixin_key(&img, &sub);
        self.wbi = Some(k.clone());
        Ok(k)
    }

    /// 弹幕服务器的地址和令牌（wbi 签名）。
    pub(crate) fn danmu_server(&mut self, room_id: u64) -> Result<DanmuServer, ApiError> {
        let mixin = self.mixin()?;
        let wts = (self.clock.unix_ms() / 1000).to_string();
        let mut params = vec![
            ("id".to_string(), room_id.to_string()),
            ("type".to_string(), "0".to_string()),
            ("web_location".to_string(), "444.8".to_string()),
            ("wts".to_string(), wts),
        ];
        let w_rid = wbi_sign(&params, &mixin);
        params.push(("w_rid".to_string(), w_rid));
        let data = self.get_data(LIVE_API, "/xlive/web-room/v1/index/getDanmuInfo", &params)?;
        let token = data
            .get("token")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
            .ok_or_else(|| ApiError::Format("getDanmuInfo: no token".into()))?
            .to_string();
        let hosts: Vec<(String, u16)> = data
            .get("host_list")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|h| {
                        let host = h.get("host")?.as_str()?.to_string();
                        let port = u16::try_from(h.get("wss_port")?.as_u64()?).ok()?;
                        (port != 0 && !host.is_empty()).then_some((host, port))
                    })
                    .collect()
            })
            .unwrap_or_default();
        if hosts.is_empty() {
            return Err(ApiError::Format("getDanmuInfo: no host".into()));
        }
        Ok(DanmuServer { token, hosts })
    }

    /// 查登录态：有效交回（用户编号，昵称），无效交回 `None`。
    pub(crate) fn nav_user(&mut self) -> Result<Option<(u64, String)>, ApiError> {
        let v = self.get(MAIN_API, "/x/web-interface/nav", &[])?;
        let logged = v.pointer("/data/isLogin").and_then(Value::as_bool) == Some(true);
        if !logged {
            return match v.get("code").and_then(Value::as_i64) {
                Some(0 | -101) => Ok(None),
                _ => check_code(&v).map(|()| None),
            };
        }
        let mid = v.pointer("/data/mid").and_then(Value::as_u64);
        let uname = v.pointer("/data/uname").and_then(Value::as_str);
        match (mid, uname) {
            (Some(mid), Some(name)) => Ok(Some((mid, name.to_string()))),
            _ => Err(ApiError::Format("nav: no mid/uname".into())),
        }
    }
}

fn check_code(v: &Value) -> Result<(), ApiError> {
    match v.get("code").and_then(Value::as_i64) {
        Some(0) => Ok(()),
        Some(code) => {
            let message = v
                .get("message")
                .or_else(|| v.get("msg"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            Err(ApiError::Code { code, message })
        }
        None => Err(ApiError::Format("no code".into())),
    }
}

#[cfg(test)]
mod tests;
