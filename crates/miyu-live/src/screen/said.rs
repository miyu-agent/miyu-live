//! `status` 里直播画面的那一句，三种语言。OBS 菜单和勾选框的名字照 OBS 自己的翻译。

use serde_json::{Value, json};

use crate::human::pick;

/// 现在看不看得到。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// 设置里关着。
    Off,
    /// 没有找到 OBS 的配置。
    Missing,
    /// OBS 的 WebSocket 服务没有打开。
    Closed,
    /// 服务不认密码。
    Password,
    /// 服务打开了，连不上。
    Unreachable,
    /// 服务打开了，还没有要过。
    Ready,
    /// 看得到，上一张是几秒以前的。
    Seen(u64),
}

impl State {
    /// `status` 的 JSON。
    #[must_use]
    pub fn json(self) -> Value {
        let state = match self {
            State::Off => "off",
            State::Missing => "missing",
            State::Closed => "closed",
            State::Password => "password",
            State::Unreachable => "unreachable",
            State::Ready => "ready",
            State::Seen(seconds) => return json!({"state": "seen", "age_s": seconds}),
        };
        json!({"state": state})
    }

    /// 给人看的那一句。
    #[must_use]
    pub fn say(self, language: &str) -> String {
        let three = match self {
            State::Off => [
                "直播画面：不给 AI 看（设置里关着）",
                "Stream picture: not shown to the AI (turned off in the settings)",
                "配信画面：AI に見せません（設定でオフ）",
            ],
            State::Missing => [
                "直播画面：AI 看不到，没有找到 OBS 的配置",
                "Stream picture: the AI can't see it; no OBS configuration was found",
                "配信画面：AI には見えません。OBS の設定が見つかりません",
            ],
            State::Closed => [
                "直播画面：AI 看不到，OBS 的 WebSocket 服务器没有打开。在 OBS 的菜单 工具 → WebSocket 服务器设置 里勾选「开启 WebSocket 服务器」",
                "Stream picture: the AI can't see it; OBS's WebSocket server is off. In OBS, open Tools → WebSocket Server Settings and tick \"Enable WebSocket server\"",
                "配信画面：AI には見えません。OBS の WebSocket サーバーがオフです。OBS の ツール → WebSocket サーバー設定 で「WebSocketサーバーを有効にする」にチェックを入れてください",
            ],
            State::Password => [
                "直播画面：AI 看不到，OBS 的 WebSocket 服务器不接受它配置里的密码。重新启动 OBS 再试",
                "Stream picture: the AI can't see it; OBS's WebSocket server did not accept the password in its configuration. Restart OBS and try again",
                "配信画面：AI には見えません。OBS の WebSocket サーバーが設定のパスワードを受け付けません。OBS を再起動してください",
            ],
            State::Unreachable => [
                "直播画面：AI 看不到，连不上 OBS。请确认 OBS 正在运行",
                "Stream picture: the AI can't see it; OBS can't be reached. Check that OBS is running",
                "配信画面：AI には見えません。OBS に接続できません。OBS が起動しているか確認してください",
            ],
            State::Ready => [
                "直播画面：OBS 的 WebSocket 服务器已经打开，AI 回答以前会先看画面",
                "Stream picture: OBS's WebSocket server is on; the AI looks at the picture before it answers",
                "配信画面：OBS の WebSocket サーバーはオンです。AI は答える前に画面を見ます",
            ],
            State::Seen(_) => [
                "直播画面：AI 看得到，上一张是 {0} 秒以前的",
                "Stream picture: the AI can see it; the last one was {0} seconds ago",
                "配信画面：AI に見えています。前回は {0} 秒前",
            ],
        };
        let seconds = match self {
            State::Seen(seconds) => seconds.to_string(),
            _ => String::new(),
        };
        pick(language, three, &[&seconds])
    }
}
