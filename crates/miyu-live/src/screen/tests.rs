//! 直播画面（施工 LV-80），对着假的 OBS、假的核心、手拨的钟：记成谁、什么样，几乎没变的不再放，什么时候一定重新放，拿不到的
//! 怎么回，密码不进日志。总线上的方法、设置、`status` 在 `service/tests/look.rs`。

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use live_obs::{Access, Dial, Finder, Found, Wire, WireError};
use miyu_ext::{Core, FakeCore};
use serde_json::{Value, json};

use super::{AGAIN_MS, SCREEN, Screen, text};
use crate::clock::ManualClock;
use crate::eventlog::EventLog;
use crate::lines::OWNER;
use crate::testdir::TempDir;

/// 假的 OBS 的密码：一眼认得出，哪里都不该有它。
pub const PASSWORD: &str = "FAKE-OBS-PASSWORD";

struct State {
    found: Found,
    up: bool,
    /// 画面：每一格的灰度。
    cells: Vec<u8>,
    /// 要过几张给模型看的（JPEG）。
    shots: usize,
    /// 要截图时等这么久才答。
    slow: Duration,
}

/// 假的 OBS：画面是 64×36 的灰度，要小的给真的 PNG，要大的给一句话当 JPEG。
#[derive(Clone)]
pub struct FakeObs(Arc<Mutex<State>>);

impl FakeObs {
    /// 开着服务，画面全是灰的。
    pub fn new() -> FakeObs {
        FakeObs(Arc::new(Mutex::new(State {
            found: Found::On(Access::new(4455, Some(PASSWORD))),
            up: true,
            cells: vec![100; 64 * 36],
            shots: 0,
            slow: Duration::ZERO,
        })))
    }

    fn with<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        change(&mut self.0.lock().unwrap())
    }

    /// 现在找到的是 `found`。
    pub fn set_found(&self, found: Found) {
        self.with(|state| state.found = found);
    }

    /// 端口上有没有人听。
    pub fn set_up(&self, up: bool) {
        self.with(|state| state.up = up);
    }

    /// 头 `count` 格换一个灰度。
    fn change(&self, count: usize) {
        self.with(|state| {
            for cell in &mut state.cells[..count] {
                *cell = cell.wrapping_add(60);
            }
        });
    }

    fn shots(&self) -> usize {
        self.with(|state| state.shots)
    }

    /// 让 `screen` 对着它。
    pub fn show(&self, screen: &Screen) {
        screen.watch(Arc::new(self.clone()), Box::new(self.clone()));
    }
}

/// 灰度的 PNG。
fn png(width: u32, cells: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let height = u32::try_from(cells.len()).unwrap() / width;
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(cells).unwrap();
    writer.finish().unwrap();
    bytes
}

impl Finder for FakeObs {
    fn find(&self) -> Found {
        self.with(|state| state.found.clone())
    }
}

impl Dial for FakeObs {
    fn dial(&self, _port: u16, _within: Duration) -> Result<Box<dyn Wire>, WireError> {
        if !self.with(|state| state.up) {
            return Err(WireError::Broken("connection refused".into()));
        }
        let hello = json!({"op": 0, "d": {"rpcVersion": 1,
                           "authentication": {"challenge": "Yw==", "salt": "cw=="}}});
        Ok(Box::new(Line(self.clone(), [hello.to_string()].into())))
    }
}

struct Line(FakeObs, VecDeque<String>);

impl Wire for Line {
    fn send(&mut self, text: &str) -> Result<(), WireError> {
        let message: Value = serde_json::from_str(text).unwrap();
        let data = &message["d"];
        let answer = if message["op"] == 1 {
            json!({"op": 2, "d": {"negotiatedRpcVersion": 1}})
        } else {
            let given = if data["requestType"] == "GetCurrentProgramScene" {
                json!({"sceneName": "样本场景"})
            } else {
                std::thread::sleep(self.0.with(|state| state.slow));
                let image = self.0.with(|state| {
                    if data["requestData"]["imageFormat"] == "png" {
                        return png(64, &state.cells);
                    }
                    state.shots += 1;
                    format!("jpeg {}", state.shots).into_bytes()
                });
                json!({"imageData": format!("data:image/x;base64,{}", BASE64.encode(image))})
            };
            json!({"op": 7, "d": {"requestId": data["requestId"],
                   "requestStatus": {"result": true, "code": 100}, "responseData": given}})
        };
        self.1.push_back(answer.to_string());
        Ok(())
    }

    fn recv(&mut self, _within: Duration) -> Result<String, WireError> {
        self.1.pop_front().ok_or(WireError::TimedOut)
    }
}

struct Rig {
    core: FakeCore,
    client: Core,
    obs: FakeObs,
    screen: Screen,
    clock: ManualClock,
    dir: TempDir,
}

impl Rig {
    fn new(name: &str) -> Rig {
        let (core, client) = crate::testing::rig();
        core.answer("blob.put", |params| {
            Ok(
                json!({"blob": "sha256:00", "kind": "image", "media_type": "image/jpeg",
                      "name": params["name"], "width": 1280, "height": 720}),
            )
        });
        let obs = FakeObs::new();
        let clock = ManualClock::default();
        let dir = TempDir::new(name);
        let screen = Screen::new(
            Arc::new(EventLog::new(Some(dir.path()))),
            Arc::new(clock.clone()),
            Arc::new(obs.clone()),
            Box::new(obs.clone()),
        );
        Rig {
            core,
            client,
            obs,
            screen,
            clock,
            dir,
        }
    }

    fn look(&self) -> Value {
        self.screen.look(&self.client, "s1", false)
    }

    /// 引擎照着开了一轮。
    fn round(&self) {
        self.screen
            .heard(&[json!({"kind": "round", "round": 1, "state": "started"})]);
    }

    /// 放一张、开了一轮。
    fn shown(&self) {
        assert!(self.look()["seq"].is_u64());
        self.round();
    }

    fn sent(&self, method: &str) -> Vec<Value> {
        crate::testing::calls(&self.core)
            .into_iter()
            .filter(|(name, _)| name == method)
            .map(|(_, params)| params)
            .collect()
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join(crate::eventlog::FILE)).unwrap_or_default()
    }
}

/// 拿到的一张：存成 blob、记成一行旁听、带着图，交回序号；要的是 OBS 给的那几个字节。
#[test]
fn a_picture_becomes_one_line_with_the_image() {
    let rig = Rig::new("screen-line");
    assert_eq!(rig.look(), json!({"seq": 10}));
    assert_eq!(
        rig.sent("blob.put"),
        [json!({"data": BASE64.encode("jpeg 1"), "name": "stream.jpg"})]
    );
    let lines = rig.sent("session.send");
    assert_eq!(lines.len(), 1);
    let line = &lines[0];
    assert_eq!(line["session"], "s1");
    assert_eq!(line["venue"]["ambient"], true);
    assert_eq!(line["venue"]["name"], "screen");
    assert_eq!(
        line["attachments"],
        json!([{"blob": "sha256:00", "name": "stream.jpg", "media_type": "image/jpeg"}])
    );
    let said = line["text"].as_str().unwrap();
    let time = said
        .strip_prefix("(picture of the stream at ")
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap();
    assert!(
        time.len() == 8
            && time.chars().enumerate().all(|(at, c)| if at % 3 == 2 {
                c == ':'
            } else {
                c.is_ascii_digit()
            }),
        "{said}"
    );
    // 每一张的消息编号都不一样，核心不会当成重发的。
    rig.obs.change(2_000);
    rig.look();
    let lines = rig.sent("session.send");
    assert_ne!(lines[0]["venue"]["msg"], lines[1]["venue"]["msg"]);
}

/// 引擎没说这一轮全是主人说的：记成画面自己、可信，**一定不是主人**；说了的才记成主人。
#[test]
fn only_the_engines_word_makes_it_the_owners_line() {
    let rig = Rig::new("screen-owner");
    rig.screen.look(&rig.client, "s1", false);
    rig.obs.change(2_000);
    rig.screen.look(&rig.client, "s1", true);
    let speakers: Vec<Value> = rig
        .sent("session.send")
        .iter()
        .map(|line| line["as"].clone())
        .collect();
    assert_ne!(speakers[0]["external"], OWNER);
    assert_eq!(
        speakers,
        [
            json!({"external": SCREEN, "trusted": true}),
            json!({"external": OWNER})
        ]
    );
}

/// 几乎没变的回「没变」，不再放、不再要大的那一张；变得多了的再放；一点点变化（鼠标、时钟）不算。
#[test]
fn an_unchanged_picture_is_not_put_again() {
    let rig = Rig::new("screen-same");
    rig.shown();
    assert_eq!(rig.look(), json!({"same": true}));
    rig.obs.change(10);
    assert_eq!(rig.look(), json!({"same": true}));
    assert_eq!((rig.obs.shots(), rig.sent("session.send").len()), (1, 1));
    rig.obs.change(60);
    assert_eq!(rig.look(), json!({"seq": 11}));
    rig.round();
    assert_eq!(rig.look(), json!({"same": true}));
}

/// 没变也一定重新放的：满 60 秒；会话被压缩、清空了；换了会话；上一张放了以后那一轮没开成。
#[test]
fn the_same_picture_is_put_again_when_the_model_no_longer_has_it() {
    let rig = Rig::new("screen-again");
    rig.shown();
    rig.clock.advance(AGAIN_MS - 1);
    assert_eq!(rig.look(), json!({"same": true}));
    rig.clock.advance(1);
    rig.shown();
    assert_eq!(rig.look(), json!({"same": true}));
    rig.screen
        .heard(&[json!({"kind": "cleared", "session": "s9", "why": "auto"})]);
    assert_eq!(rig.look(), json!({"same": true}), "another session");
    rig.screen
        .heard(&[json!({"kind": "cleared", "session": "s1", "why": "auto"})]);
    assert!(rig.look()["seq"].is_u64(), "compacted");
    assert!(rig.look()["seq"].is_u64(), "the round never opened");
    rig.round();
    assert_eq!(rig.look(), json!({"same": true}));
    let other = rig.screen.look(&rig.client, "s2", false);
    assert!(other["seq"].is_u64(), "a new session");
}

/// 拿不到：服务没开、找不到配置、连不上，都回没有，什么都不记；原因变了才写一行日志；密码哪里都没有。
#[test]
fn without_a_picture_nothing_is_recorded() {
    let rig = Rig::new("screen-none");
    rig.obs.set_found(Found::Off);
    assert_eq!(rig.look(), json!({}));
    assert_eq!(rig.look(), json!({}));
    rig.obs.set_found(Found::Missing);
    assert_eq!(rig.look(), json!({}));
    rig.obs
        .set_found(Found::On(Access::new(4455, Some(PASSWORD))));
    rig.obs.set_up(false);
    let began = std::time::Instant::now();
    assert_eq!(rig.look(), json!({}));
    assert!(began.elapsed() < Duration::from_secs(1));
    assert!(rig.sent("session.send").is_empty() && rig.sent("blob.put").is_empty());
    rig.obs.set_up(true);
    rig.clock.advance(live_obs::REST_MS);
    rig.shown();
    let log = rig.log();
    assert_eq!(log.matches("\"trouble\"").count(), 4, "{log}");
    assert!(!log.contains(PASSWORD), "{log}");
    assert!(!format!("{:?}", rig.core.received()).contains(PASSWORD));
}

/// 核心不收（存不下、记不进）：回没有，写一行日志，下一次照样再试。
#[test]
fn a_core_that_refuses_gets_another_try() {
    for method in ["blob.put", "session.send"] {
        let rig = Rig::new(&format!("screen-refused-{method}"));
        rig.core.answer(method, |_| {
            Err(json!({"code": -32010, "message": "no", "data": {"reason": "denied"}}))
        });
        assert_eq!(rig.look(), json!({}));
        assert_eq!(rig.look(), json!({}));
        assert_eq!(rig.sent(method).len(), 2);
        assert!(rig.log().contains("\"denied\""));
    }
}

/// 拖过了引擎等的 1.5 秒：引擎已经不要这一张了，当没有放过，下一次重新放。
#[test]
fn a_late_picture_does_not_count() {
    let rig = Rig::new("screen-late");
    rig.core.answer("blob.put", |_| {
        std::thread::sleep(Duration::from_millis(350));
        Ok(json!({"blob": "sha256:00", "name": "stream.jpg", "media_type": "image/jpeg"}))
    });
    rig.core.answer("session.send", |_| {
        std::thread::sleep(Duration::from_millis(350));
        Ok(json!({"events": [10]}))
    });
    rig.obs
        .with(|state| state.slow = Duration::from_millis(420));
    rig.look();
    rig.round();
    rig.obs.with(|state| state.slow = Duration::ZERO);
    rig.core
        .answer("session.send", |_| Ok(json!({"events": [11]})));
    assert_eq!(rig.look(), json!({"seq": 11}));
}

/// 时间写成时、分、秒，两位；不合理的时刻不让它崩。
#[test]
fn the_text_never_fails() {
    assert!(text(1_700_000_000_000).ends_with(')'));
    assert_eq!(text(u64::MAX), "(picture of the stream at )");
}

/// 小图：彩色的换成灰度；大小不一样、读不懂的不算一样。
#[test]
fn thumbs_compare_gray_cells() {
    use super::Thumb;
    let gray = Thumb::from_png(&png(4, &[10, 20, 30, 40])).unwrap();
    assert!(gray.near(&gray));
    assert!(!gray.near(&Thumb::from_png(&png(2, &[10, 20, 30, 40])).unwrap()));
    assert!(!gray.near(&Thumb::from_png(&png(4, &[10, 20, 30, 40, 1, 2, 3, 4])).unwrap()));
    assert!(gray.near(&Thumb::from_png(&png(4, &[15, 25, 35, 45])).unwrap()));
    assert!(Thumb::from_png(b"not a png").is_none());
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[200, 200, 200, 255]).unwrap();
    writer.finish().unwrap();
    let color = Thumb::from_png(&bytes).unwrap();
    assert_eq!(color, Thumb::from_png(&png(1, &[200])).unwrap());
}
