//! 假的对话引擎（施工 LV-67）：和真的一样手里记着场景，`conversation.status` 的 `scene` 照它报；可以让它重启（场景没了）、
//! 不在（核心回的码）、拒绝交场景、手里是别的包的场景。

use std::sync::{Arc, Mutex};

use miyu_ext::FakeCore;
use serde_json::{Value, json};

#[derive(Default)]
struct State {
    /// 现在的场景（场所编号）；没有是 `null`。
    scene: Value,
    /// 什么都答不了：核心回的 `data`。
    away: Option<Value>,
    /// 交场景的时候拒绝：回的 `data`。
    refuse: Option<Value>,
    /// 这个会话删了：交它的场景回 `session_not_found`。
    deleted: Option<String>,
    /// 旧的引擎：`status` 没有 `scene` 这一格。
    old: bool,
    banned: usize,
    rest: Value,
    /// 交场景的参数，照先后（被拒的也算）。
    opens: Vec<Value>,
    /// 单独问过几次 `status`（交场景以后核对的那一次不算）。
    asked: usize,
    checking: bool,
}

/// 假的对话引擎。
#[derive(Clone, Default)]
pub struct FakeEngine(Arc<Mutex<State>>);

fn error(data: &Value) -> Value {
    json!({"code": -32010, "message": "x", "data": data})
}

impl FakeEngine {
    /// 核心的 `bus.call` 由它答。
    pub fn install(core: &FakeCore) -> FakeEngine {
        let engine = FakeEngine::default();
        let state = Arc::clone(&engine.0);
        core.answer("bus.call", move |params| {
            let mut state = state.lock().unwrap();
            state.call(params["method"].as_str().unwrap_or(""), &params["params"])
        });
        engine
    }

    /// 重启了：场景没有了。
    pub fn restart(&self) {
        self.set_scene(None);
    }

    /// 现在手里的场景换成 `venue`（别的包的），`None` 是没有。
    pub fn set_scene(&self, venue: Option<&str>) {
        self.0.lock().unwrap().scene = venue.map_or(Value::Null, Value::from);
    }

    /// 现在手里的场景。
    pub fn scene(&self) -> Option<String> {
        self.0.lock().unwrap().scene.as_str().map(str::to_string)
    }

    /// 什么都答不了（核心回 `data`）；`None` 是又在了。
    pub fn away(&self, data: Option<Value>) {
        self.0.lock().unwrap().away = data;
    }

    /// 交场景的都拒绝（回 `data`）；`None` 是照收。
    pub fn refuse(&self, data: Option<Value>) {
        self.0.lock().unwrap().refuse = data;
    }

    /// 会话 `session` 删了。
    pub fn delete(&self, session: &str) {
        self.0.lock().unwrap().deleted = Some(session.to_string());
    }

    /// `status` 不带 `scene` 这一格。
    pub fn old(&self) {
        self.0.lock().unwrap().old = true;
    }

    /// 交场景的参数，照先后。
    pub fn opens(&self) -> Vec<Value> {
        self.0.lock().unwrap().opens.clone()
    }

    /// 单独问过几次 `status`。
    pub fn asked(&self) -> usize {
        self.0.lock().unwrap().asked
    }
}

impl State {
    fn call(&mut self, method: &str, params: &Value) -> Result<Value, Value> {
        let checking = std::mem::take(&mut self.checking);
        if method == "status" && !checking {
            self.asked += 1;
        }
        if method == "scene" && params["on"] == true {
            self.opens.push(params.clone());
        }
        if let Some(away) = &self.away {
            return Err(error(away));
        }
        match method {
            "scene" if params["on"] == true => {
                if self.deleted.as_deref() == params["session"].as_str() {
                    return Err(error(
                        &json!({"reason": "method_failed", "code": "session_not_found"}),
                    ));
                }
                if let Some(refuse) = &self.refuse {
                    return Err(error(refuse));
                }
                if self.scene.is_string() && self.scene != params["venue"] {
                    return Err(error(&json!({"reason": "method_failed", "code": "busy"})));
                }
                self.scene = params["venue"].clone();
                self.banned = params["banned"].as_array().map_or(0, Vec::len);
                self.rest = params["plain_after_ms"].clone();
                self.checking = true;
                Ok(json!({"plugins": ["voice-assistant-silent"], "names": ["小助手"]}))
            }
            "scene" => {
                self.scene = Value::Null;
                Ok(json!({}))
            }
            "write" if self.scene.is_null() => Err(error(
                &json!({"reason": "method_failed", "code": "no_scene"}),
            )),
            "status" => {
                let mut status = json!({"banned": self.banned, "plain_after_ms": self.rest,
                                        "names": ["小助手"], "scene": self.scene});
                if self.old
                    && let Some(status) = status.as_object_mut()
                {
                    status.remove("scene");
                }
                Ok(status)
            }
            _ => Ok(json!({})),
        }
    }
}
