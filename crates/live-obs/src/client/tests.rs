//! 协议那几句，对着一个假的 OBS：握手（有密码、没密码、密码错）、拿到图、断了重连、连不上歇着、到时限；密码不出现在任何
//! 输出里。都不碰网络，不真的等。

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};

use super::{Format, Obs, REST_MS, Trouble, proof};
use crate::access::{Access, Finder, Found};
use crate::wire::{Dial, Wire, WireError};

const PASSWORD: &str = "FAKE-OBS-PASSWORD";
const SECOND: Duration = Duration::from_secs(1);

/// 假的 OBS 的样子。
struct State {
    found: Found,
    /// 要什么密码；`None` 不要。
    password: Option<String>,
    /// 端口上有没有人听。
    up: bool,
    /// 连着的那些线都断了：换一代。
    generation: u32,
    /// 收到请求不回。
    silent: bool,
    /// 截图回这个状态码，不给图。
    refuse: Option<u64>,
    dials: u32,
    /// 收到的请求，照先后。
    asked: Vec<Value>,
    identified: Vec<Value>,
}

#[derive(Clone)]
struct FakeObs(Arc<Mutex<State>>);

struct Line {
    obs: FakeObs,
    generation: u32,
    out: VecDeque<String>,
}

impl FakeObs {
    fn new(password: Option<&str>) -> FakeObs {
        FakeObs(Arc::new(Mutex::new(State {
            found: Found::On(Access::new(4455, password)),
            password: password.map(str::to_string),
            up: true,
            generation: 0,
            silent: false,
            refuse: None,
            dials: 0,
            asked: Vec::new(),
            identified: Vec::new(),
        })))
    }

    fn with<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        change(&mut self.0.lock().unwrap())
    }

    fn client(&self) -> Obs {
        Obs::new(Box::new(self.clone()), Box::new(self.clone()))
    }
}

impl Finder for FakeObs {
    fn find(&self) -> Found {
        self.with(|state| state.found.clone())
    }
}

impl Dial for FakeObs {
    fn dial(&self, port: u16, _within: Duration) -> Result<Box<dyn Wire>, WireError> {
        assert_eq!(port, 4455);
        self.with(|state| {
            state.dials += 1;
            if !state.up {
                return Err(WireError::Broken("connection refused".into()));
            }
            let mut hello = json!({"obsWebSocketVersion": "5.6.3", "rpcVersion": 1});
            if state.password.is_some() {
                hello["authentication"] = json!({"challenge": "Y2hhbGxlbmdl", "salt": "c2FsdA=="});
            }
            let line = Line {
                obs: self.clone(),
                generation: state.generation,
                out: [json!({"op": 0, "d": hello}).to_string()].into(),
            };
            Ok(Box::new(line) as Box<dyn Wire>)
        })
    }
}

impl Wire for Line {
    fn send(&mut self, text: &str) -> Result<(), WireError> {
        let message: Value = serde_json::from_str(text).unwrap();
        let data = &message["d"];
        let answers = self.obs.with(|state| {
            if state.generation != self.generation {
                return Err(WireError::Closed(None));
            }
            if message["op"] == 1 {
                state.identified.push(data.clone());
                let right = state.password.as_deref().is_none_or(|password| {
                    data["authentication"] == proof(password, "c2FsdA==", "Y2hhbGxlbmdl")
                });
                return Ok(if right {
                    vec![json!({"op": 2, "d": {"negotiatedRpcVersion": 1}})]
                } else {
                    Vec::new()
                });
            }
            assert_eq!(message["op"], 6);
            state.asked.push(data.clone());
            if state.silent {
                return Ok(Vec::new());
            }
            let (mut status, mut answer) = (json!({"result": true, "code": 100}), json!({}));
            if data["requestType"] == "GetCurrentProgramScene" {
                answer = json!({"sceneName": "样本场景", "currentProgramSceneName": "样本场景"});
            } else if let Some(code) = state.refuse {
                status = json!({"result": false, "code": code, "comment": "no"});
            } else {
                let format = data["requestData"]["imageFormat"].as_str().unwrap();
                let bytes = BASE64.encode(format!("{format} bytes"));
                answer = json!({"imageData": format!("data:image/{format};base64,{bytes}")});
            }
            let reply = |id: &Value| {
                json!({"op": 7, "d": {"requestType": data["requestType"], "requestId": id,
                       "requestStatus": status, "responseData": answer}})
            };
            // 夹一条事件、一条别的请求的回应：都不该当成自己的。
            Ok(vec![
                json!({"op": 5, "d": {"eventType": "X"}}),
                reply(&json!("other")),
                reply(&data["requestId"]),
            ])
        })?;
        self.out.extend(answers.iter().map(Value::to_string));
        Ok(())
    }

    fn recv(&mut self, _within: Duration) -> Result<String, WireError> {
        if let Some(text) = self.out.pop_front() {
            return Ok(text);
        }
        self.obs.with(|state| {
            let refused = state.password.is_some() && !state.silent && state.asked.is_empty();
            Err(if refused {
                WireError::Closed(Some(4009))
            } else {
                WireError::TimedOut
            })
        })
    }
}

/// 要一张 JPEG，交回字节。
fn shot(obs: &mut Obs, now: u64) -> Result<Vec<u8>, Trouble> {
    obs.view(now, SECOND)?.picture(Format::Jpeg(80), 1280)
}

/// 协议文档里的例子，和另外拿别的程序算的一组。
#[test]
fn the_proof_matches_the_protocol() {
    assert_eq!(
        proof(
            "supersecretpassword",
            "lM1GncleQOaCu9lT1yeUZhFYnqhsLLP1G5lAGo3ixaI=",
            "+IxH4CnCiqpX1rM9scsNynZzbOe4KhDeYcTNS3PDaeY="
        ),
        "1Ct943GAT+6YQUUX47Ia/ncufilbe6+oD6lY+5kaCu4="
    );
    assert_eq!(
        proof("样本密码 1", "c2FsdA==", "Y2hhbGxlbmdl"),
        "QeSXwM546ueFWu/AcTJv3AglkCLgCBm1iM57MgKiYt0="
    );
}

/// 有密码、没密码都握得上，拿得到图；连接留着重用；要的是当前场景、宽 1280 的 JPEG 和小的 PNG。
#[test]
fn a_picture_comes_with_and_without_a_password() {
    for password in [None, Some(PASSWORD)] {
        let fake = FakeObs::new(password);
        let mut obs = fake.client();
        assert_eq!(shot(&mut obs, 0).unwrap(), b"jpg bytes");
        let mut view = obs.view(10, SECOND).unwrap();
        assert_eq!(view.picture(Format::Png, 64).unwrap(), b"png bytes");
        assert_eq!(view.picture(Format::Jpeg(80), 1280).unwrap(), b"jpg bytes");
        fake.with(|state| {
            assert_eq!(state.dials, 1, "the connection is kept");
            assert_eq!(state.identified.len(), 1);
            assert_eq!(state.identified[0]["eventSubscriptions"], 0);
            assert_eq!(
                state.identified[0].get("authentication").is_some(),
                password.is_some()
            );
            let asked: Vec<&Value> = state.asked.iter().map(|one| &one["requestData"]).collect();
            assert_eq!(
                *asked[1],
                json!({"sourceName": "样本场景", "imageFormat": "jpg", "imageWidth": 1280,
                       "imageCompressionQuality": 80})
            );
            assert_eq!(
                *asked[3],
                json!({"sourceName": "样本场景", "imageFormat": "png", "imageWidth": 64})
            );
        });
    }
}

/// 密码不对、服务要密码而配置里没有：说密码不对，歇着；人改了配置里的密码，不等歇完马上再试。
#[test]
fn a_wrong_password_rests_until_the_config_changes() {
    for wrong in [Some("FAKE-WRONG"), None] {
        let fake = FakeObs::new(Some(PASSWORD));
        fake.with(|state| state.found = Found::On(Access::new(4455, wrong)));
        let mut obs = fake.client();
        assert_eq!(shot(&mut obs, 0), Err(Trouble::Password));
        assert_eq!(shot(&mut obs, 1_000), Err(Trouble::Password));
        assert_eq!(fake.with(|state| state.dials), 1);
        fake.with(|state| state.found = Found::On(Access::new(4455, Some(PASSWORD))));
        assert_eq!(shot(&mut obs, 2_000).unwrap(), b"jpg bytes");
    }
}

/// 连不上：30 秒里不再试，到了再试；试成了照常。
#[test]
fn an_absent_obs_is_not_dialled_again_for_thirty_seconds() {
    let fake = FakeObs::new(None);
    fake.with(|state| state.up = false);
    let mut obs = fake.client();
    for now in [0, 1, REST_MS - 1] {
        assert!(matches!(shot(&mut obs, now), Err(Trouble::Unreachable(_))));
    }
    assert_eq!(fake.with(|state| state.dials), 1);
    fake.with(|state| state.up = true);
    assert_eq!(shot(&mut obs, REST_MS).unwrap(), b"jpg bytes");
    assert_eq!(fake.with(|state| state.dials), 2);
}

/// 连着的断了（OBS 重启过）：下一次要的时候当场重连。
#[test]
fn a_dropped_connection_is_made_again() {
    let fake = FakeObs::new(None);
    let mut obs = fake.client();
    shot(&mut obs, 0).unwrap();
    fake.with(|state| state.generation += 1);
    assert_eq!(shot(&mut obs, 5).unwrap(), b"jpg bytes");
    assert_eq!(fake.with(|state| state.dials), 2);
}

/// 到时限：说到时限，丢掉这条连接（晚到的回应不会算到下一次头上），下一次重连。总时限用完了，一句都不再发。
#[test]
fn a_silent_obs_times_out_and_the_line_is_dropped() {
    let fake = FakeObs::new(None);
    let mut obs = fake.client();
    shot(&mut obs, 0).unwrap();
    fake.with(|state| state.silent = true);
    assert_eq!(shot(&mut obs, 1), Err(Trouble::TimedOut));
    fake.with(|state| state.silent = false);
    assert_eq!(shot(&mut obs, 2).unwrap(), b"jpg bytes");
    assert_eq!(fake.with(|state| state.dials), 2);
    let before = fake.with(|state| state.asked.len());
    let mut view = obs.view(3, Duration::from_millis(30)).unwrap();
    std::thread::sleep(Duration::from_millis(40));
    assert_eq!(view.picture(Format::Png, 64), Err(Trouble::TimedOut));
    assert_eq!(fake.with(|state| state.asked.len()), before + 2);
}

/// OBS 说做不了（还没准备好、没有这个场景）：说是哪个请求、状态码，连接留着。
#[test]
fn a_refused_request_keeps_the_connection() {
    let fake = FakeObs::new(None);
    fake.with(|state| state.refuse = Some(207));
    let mut obs = fake.client();
    let refused = Trouble::Refused("GetSourceScreenshot".into(), 207);
    assert_eq!(shot(&mut obs, 0), Err(refused));
    fake.with(|state| state.refuse = None);
    assert_eq!(shot(&mut obs, 1).unwrap(), b"jpg bytes");
    assert_eq!(fake.with(|state| state.dials), 1);
}

/// 服务没打开、没有配置：不连；后来关掉的，留着的连接也不用了。
#[test]
fn a_closed_server_is_not_dialled() {
    let fake = FakeObs::new(None);
    let mut obs = fake.client();
    shot(&mut obs, 0).unwrap();
    for (found, why) in [
        (Found::Off, Trouble::Off),
        (Found::Missing, Trouble::Missing),
    ] {
        fake.with(|state| state.found = found.clone());
        assert_eq!(obs.found(), found);
        assert_eq!(shot(&mut obs, 1), Err(why));
    }
    assert_eq!(fake.with(|state| state.dials), 1);
}

/// 密码不出现在报错、原因里。
#[test]
fn no_trouble_tells_the_password() {
    let fake = FakeObs::new(Some("FAKE-RIGHT"));
    fake.with(|state| state.found = Found::On(Access::new(4455, Some(PASSWORD))));
    let mut obs = fake.client();
    let refused = shot(&mut obs, 0);
    fake.with(|state| state.up = false);
    let unreachable = shot(&mut obs, REST_MS);
    let said = format!("{refused:?}{unreachable:?}{:?}", obs.found());
    assert!(!said.contains(PASSWORD), "{said}");
}
