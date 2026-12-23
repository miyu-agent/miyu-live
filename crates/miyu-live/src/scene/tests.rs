//! 认错误码（施工 LV-66）：「对话引擎没有就绪」只照核心和引擎真的会回的码认。
//!
//! 每一条都是整条错误，照核心 2026.12.5 写的抄：`no_provider`、`not_exported` 在 `backstage/bus.rs` 照名字找包的那一步，
//! `program_not_running`、`unregistered`、`method_timeout`、`method_failed` 在 `backstage/calls.rs` 转过去的那一步，写法在
//! `refusal/package.rs`（公开的文档是 `docs/zh/reference/bus.md`、`packages.md` 的错误表）。`not_ready` 是引擎自己的码。

use serde_json::{Value, json};

use crate::auto::classify;
use crate::scene::{self, Refused, Venue};
use crate::stage::OnError;
use crate::testing::rig;

/// 核心拒了 `bus.call` 的那一条：`-32010`，`data` 里是 `reason` 和跟着它的几格。
fn core_error(data: &Value) -> Value {
    json!({"code": -32010, "message": "x", "data": data})
}

/// 引擎回了 `data`：交场景、要叫法各得到什么。
fn both(data: &Value) -> [Refused; 2] {
    let (core, client) = rig();
    let error = core_error(data);
    core.answer("bus.call", move |_| Err(error.clone()));
    let venue = Venue {
        room: 90001,
        id: "live:90001".into(),
        session: "s1".into(),
    };
    [
        scene::hand_over(&client, &venue, &[]).unwrap_err().0,
        scene::names(&client).unwrap_err(),
    ]
}

/// 没有就绪的几种：装了、程序还没连上核心（`program_not_running`，装着的包刚起来、正在更新重启时就是它）；连着、方法还没
/// 登记（`unregistered`，引擎在加载模型）；没有装（`no_provider`）；装的那一版没有把它交出来（`not_exported`）；登记了、
/// 引擎没起来（`not_ready`，引擎自己的码，经 `method_failed` 转来）。都从 3 秒起再试。
#[test]
fn every_not_ready_code_the_core_really_sends_is_tried_again_soon() {
    for data in [
        json!({"reason": "program_not_running"}),
        json!({"reason": "unregistered", "method": "conversation.status"}),
        json!({"reason": "no_provider", "name": "conversation"}),
        json!({"reason": "not_exported", "method": "conversation.status"}),
        json!({"reason": "method_failed", "message": "The voice engine is not running.",
               "code": "not_ready"}),
    ] {
        for got in both(&data) {
            assert_eq!(got, Refused::NoEngine, "{data}");
            assert_eq!(
                classify(&OnError::Refused(got)),
                Some(("no_engine", true)),
                "{data}"
            );
        }
    }
}

/// 别的照旧是「被拒绝」，带原因码，30 秒以后再试；核心没有的码（以前写错的 `package_not_running`）不特别认。
#[test]
fn other_codes_stay_refused() {
    for (data, code) in [
        (json!({"reason": "method_timeout"}), "method_timeout"),
        (
            json!({"reason": "method_failed", "message": "x", "code": "open_failed"}),
            "open_failed",
        ),
        (
            json!({"reason": "package_not_running"}),
            "package_not_running",
        ),
    ] {
        for got in both(&data) {
            assert!(
                matches!(&got, Refused::Core { code: got, .. } if got == code),
                "{data}: {got:?}"
            );
            assert_eq!(classify(&OnError::Refused(got)), Some(("refused", false)));
        }
    }
}
