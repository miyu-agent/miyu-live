//! OBS WebSocket 协议 5.x 里用得到的几句：打招呼、应答、问当前的场景、要一张截图。
//!
//! 一条消息是 `{"op", "d"}`：服务先说 `op` 0（`Hello`，要密码的带 `authentication` 的 `challenge` 和 `salt`），这一头回 1
//! （`Identify`），服务回 2（`Identified`）；之后每次请求是 6、回应是 7，照 `requestId` 对。事件（5）一样都不订。密码不对的，
//! 服务用关闭码 4009 关掉连接。

use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::access::{Access, Finder, Found};
use crate::wire::{Dial, Wire, WireError, left};

/// 连不上以后歇多久再试；配置变了（人刚打开服务、换了密码）的不等。
pub const REST_MS: u64 = 30_000;
/// 密码不对时服务关连接的关闭码。
const WRONG_PASSWORD: u16 = 4009;
/// 说的协议版本。
const RPC: u64 = 1;

/// 为什么没有画面。都不带密码。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// 找不到 OBS 的配置。
    Missing,
    /// OBS 的 WebSocket 服务没有打开。
    Off,
    /// 服务不认配置里的密码。
    Password,
    /// 连不上、断了：是什么。
    Unreachable(String),
    /// 到时限了。
    TimedOut,
    /// OBS 说做不了：请求的名字和状态码。
    Refused(String, u64),
    /// 回的东西读不懂。
    Odd(&'static str),
}

impl From<WireError> for Trouble {
    fn from(error: WireError) -> Trouble {
        match error {
            WireError::TimedOut => Trouble::TimedOut,
            WireError::Closed(Some(WRONG_PASSWORD)) => Trouble::Password,
            other => Trouble::Unreachable(other.to_string()),
        }
    }
}

/// 图片的格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// JPEG，质量 0 到 100。
    Jpeg(u8),
    /// PNG。
    Png,
}

struct Link {
    access: Access,
    wire: Box<dyn Wire>,
}

/// 连着（或者没连着）的 OBS。
pub struct Obs {
    finder: Box<dyn Finder>,
    dial: Box<dyn Dial>,
    link: Option<Link>,
    /// 连不上的那一次：照哪一份配置、歇到什么时候、为什么。
    rest: Option<(Access, u64, Trouble)>,
    serial: u64,
}

/// 一次要画面：当前的场景，和总的时限。
pub struct View<'a> {
    obs: &'a mut Obs,
    deadline: Instant,
    scene: String,
}

impl Obs {
    /// 照 `finder` 找服务，经 `dial` 连。还没有连。
    #[must_use]
    pub fn new(finder: Box<dyn Finder>, dial: Box<dyn Dial>) -> Obs {
        Obs {
            finder,
            dial,
            link: None,
            rest: None,
            serial: 0,
        }
    }

    /// 服务现在开没开（只读配置，不连）。
    #[must_use]
    pub fn found(&self) -> Found {
        self.finder.find()
    }

    /// 准备要画面：没连着的连上，问当前是哪个场景。`now` 是此刻（单调的毫秒），`within` 是从现在起到要完图的总时限。
    /// 连着的断了的，当场重连一次。
    ///
    /// # Errors
    ///
    /// 没有画面：为什么。连不上的歇 [`REST_MS`]，这当中马上交回同一个原因。
    pub fn view(&mut self, now: u64, within: Duration) -> Result<View<'_>, Trouble> {
        let deadline = Instant::now() + within;
        let access = match self.finder.find() {
            Found::On(access) => access,
            other => {
                self.link = None;
                self.rest = None;
                return Err(if other == Found::Off {
                    Trouble::Off
                } else {
                    Trouble::Missing
                });
            }
        };
        if self.link.as_ref().is_some_and(|link| link.access != access) {
            self.link = None;
        }
        if self.link.is_some() {
            match self.scene(deadline) {
                Ok(scene) => {
                    return Ok(View {
                        obs: self,
                        deadline,
                        scene,
                    });
                }
                Err(Trouble::Unreachable(_)) => {}
                Err(why) => return Err(why),
            }
        }
        self.connect(&access, now, deadline)?;
        let scene = self.scene(deadline)?;
        Ok(View {
            obs: self,
            deadline,
            scene,
        })
    }

    /// 连上、握手。连不上的记下歇到什么时候。
    fn connect(&mut self, access: &Access, now: u64, deadline: Instant) -> Result<(), Trouble> {
        if let Some((tried, until, why)) = &self.rest
            && tried == access
            && now < *until
        {
            return Err(why.clone());
        }
        self.rest = None;
        match greet(self.dial.as_ref(), access, deadline) {
            Ok(wire) => {
                self.link = Some(Link {
                    access: access.clone(),
                    wire,
                });
                Ok(())
            }
            Err(why) => {
                self.rest = Some((access.clone(), now.saturating_add(REST_MS), why.clone()));
                Err(why)
            }
        }
    }

    fn scene(&mut self, deadline: Instant) -> Result<String, Trouble> {
        let answer = self.ask("GetCurrentProgramScene", &json!({}), deadline)?;
        // 5.x 早先的版本只有 `currentProgramSceneName`，后来的另有 `sceneName`。
        answer["sceneName"]
            .as_str()
            .or_else(|| answer["currentProgramSceneName"].as_str())
            .map(str::to_string)
            .ok_or(Trouble::Odd("no scene name"))
    }

    /// 请求一次，等它的回应。收发不成、到时限的把连接丢掉：晚到的回应不会算到下一次头上。
    fn ask(&mut self, what: &str, data: &Value, deadline: Instant) -> Result<Value, Trouble> {
        self.serial += 1;
        let id = self.serial.to_string();
        let Some(link) = self.link.as_mut() else {
            return Err(Trouble::Unreachable("not connected".into()));
        };
        let answer = exchange(link.wire.as_mut(), &id, what, data, deadline);
        if !matches!(answer, Ok(_) | Err(Trouble::Refused(..))) {
            self.link = None;
        }
        answer
    }
}

impl View<'_> {
    /// 要一张现在的画面：宽 `width` 像素，高照比例。交回图片文件的字节。
    ///
    /// # Errors
    ///
    /// 没要到：为什么。
    pub fn picture(&mut self, format: Format, width: u32) -> Result<Vec<u8>, Trouble> {
        let mut data = json!({"sourceName": self.scene, "imageWidth": width});
        match format {
            Format::Jpeg(quality) => {
                data["imageFormat"] = "jpg".into();
                data["imageCompressionQuality"] = quality.into();
            }
            Format::Png => data["imageFormat"] = "png".into(),
        }
        let answer = self.obs.ask("GetSourceScreenshot", &data, self.deadline)?;
        // `data:image/jpg;base64,…`。
        let (_, image) = answer["imageData"]
            .as_str()
            .and_then(|data| data.split_once("base64,"))
            .ok_or(Trouble::Odd("no image data"))?;
        BASE64
            .decode(image.trim())
            .map_err(|_| Trouble::Odd("bad image data"))
    }
}

/// 连上 `access`，握完协议的手。
fn greet(dial: &dyn Dial, access: &Access, deadline: Instant) -> Result<Box<dyn Wire>, Trouble> {
    let mut wire = dial.dial(access.port, left(deadline)?)?;
    let hello = expect(wire.as_mut(), 0, deadline)?;
    let mut identify = json!({"rpcVersion": RPC, "eventSubscriptions": 0});
    if let Some(wanted) = hello
        .get("authentication")
        .filter(|wanted| !wanted.is_null())
    {
        let part = |key: &str| {
            wanted[key]
                .as_str()
                .ok_or(Trouble::Odd("bad authentication"))
        };
        let password = access.password().ok_or(Trouble::Password)?;
        identify["authentication"] = proof(password, part("salt")?, part("challenge")?).into();
    }
    wire.send(&json!({"op": 1, "d": identify}).to_string())?;
    expect(wire.as_mut(), 2, deadline)?;
    Ok(wire)
}

/// 密码的应答：`base64(sha256(base64(sha256(密码 + salt)) + challenge))`。
fn proof(password: &str, salt: &str, challenge: &str) -> String {
    let hash = |text: String| BASE64.encode(Sha256::digest(text.as_bytes()));
    hash(hash(format!("{password}{salt}")) + challenge)
}

/// 收下一条 `op` 是 `wanted` 的，交回它的 `d`；别的不看。
fn expect(wire: &mut dyn Wire, wanted: u64, deadline: Instant) -> Result<Value, Trouble> {
    loop {
        let text = wire.recv(left(deadline)?)?;
        let mut message: Value =
            serde_json::from_str(&text).map_err(|_| Trouble::Odd("not JSON"))?;
        if message["op"].as_u64() == Some(wanted) {
            return Ok(message["d"].take());
        }
    }
}

fn exchange(
    wire: &mut dyn Wire,
    id: &str,
    what: &str,
    data: &Value,
    deadline: Instant,
) -> Result<Value, Trouble> {
    let request =
        json!({"op": 6, "d": {"requestType": what, "requestId": id, "requestData": data}});
    wire.send(&request.to_string())?;
    loop {
        let mut answer = expect(wire, 7, deadline)?;
        if answer["requestId"] != id {
            continue;
        }
        let status = &answer["requestStatus"];
        if status["result"] == true {
            return Ok(answer["responseData"].take());
        }
        let code = status["code"].as_u64().unwrap_or_default();
        return Err(Trouble::Refused(what.to_string(), code));
    }
}

#[cfg(test)]
mod tests;
