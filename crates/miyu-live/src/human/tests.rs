//! 挑语言、填空。

use super::{Say, say};

#[test]
fn picks_the_language_and_fills_the_blanks() {
    assert_eq!(say("zh", Say::LoggedIn, &["样本主播"]), "登录了：样本主播");
    assert_eq!(say("en", Say::LoggedIn, &["x"]), "Logged in: x");
    assert_eq!(
        say("ja", Say::Scanned, &[]),
        "読み取りました。スマホで確認してください。"
    );
    assert_eq!(
        say("fr", Say::Scanned, &[]),
        "Scanned; confirm on the phone."
    );
    assert_eq!(
        say("zh", Say::LinkRetrying, &["2", "Network"]),
        "连接：断了，2 秒后重连（Network）"
    );
}

/// 开着时改沙盒没改成的那一句（施工 LV-28 乙）：中文照施工单一字不差，英文、日文也填原因码、说现在的值。
#[test]
fn the_sandbox_not_changed_line_in_three_languages() {
    assert_eq!(
        say("zh", Say::SandboxStillOn, &["needs_approval"]),
        "沙盒没有改成：needs_approval。现在这场直播里沙盒还是开着。"
    );
    assert_eq!(
        say("zh", Say::SandboxStillOff, &["x"]),
        "沙盒没有改成：x。现在这场直播里沙盒还是关着。"
    );
    assert_eq!(
        say("en", Say::SandboxStillOff, &["x"]),
        "The sandbox was not changed: x. In this live session the sandbox is still off."
    );
    for (what, state) in [
        (Say::SandboxStillOn, "オン"),
        (Say::SandboxStillOff, "オフ"),
    ] {
        let ja = say("ja", what, &["x"]);
        assert!(ja.contains("：x。") && ja.contains(state), "{ja}");
    }
}

/// 接弹幕那一句和流量的最后一句（施工 LV-35 戊）：中文照施工单一字不差；英文、日文填同样的空。
#[test]
fn the_reply_lines_in_three_languages() {
    assert_eq!(say("zh", Say::ReplyModel, &[]), "接弹幕：由模型判断");
    assert_eq!(say("zh", Say::ReplyAll, &[]), "接弹幕：都接");
    assert_eq!(
        say("zh", Say::TrafficJudged, &["3", "2", "4", "1"]),
        "判断 3 次，其中要接 2 次；等判断太久没用上 4 条；引擎排满没交出去 1 条"
    );
    assert_eq!(say("zh", Say::Budget, &["8"]), "每分钟处理的弹幕：8 条");
    assert_eq!(say("zh", Say::TrafficBusy, &["1"]), "引擎排满没交出去 1 条");
    for language in ["en", "ja"] {
        assert_ne!(
            say(language, Say::ReplyModel, &[]),
            say(language, Say::ReplyAll, &[])
        );
        let judged = say(language, Say::TrafficJudged, &["3", "2", "4", "1"]);
        assert!(
            ['3', '2', '4', '1'].iter().all(|n| judged.contains(*n)),
            "{judged}"
        );
        assert!(!judged.contains('{'), "{judged}");
        assert!(say(language, Say::Budget, &["8"]).contains('8'));
    }
}

/// 自己开的几句（施工 LV-40 甲）：中文照施工单一字不差；英文、日文也填原因和秒数，提到命令。
#[test]
fn the_auto_lines_in_three_languages() {
    assert_eq!(
        say("zh", Say::AutoNoRoom, &[]),
        "直播：关着（没有设置直播间号，在设置里填上就会自动连上）"
    );
    assert_eq!(
        say("zh", Say::AutoRetrying, &["原因", "6"]),
        "直播：还没连上（原因），6 秒后再试"
    );
    assert_eq!(
        say("zh", Say::AutoPaused, &[]),
        "直播：停着（用 miyu live off 停的，miyu live on 恢复）"
    );
    assert_eq!(
        say("zh", Say::OffKeepsRoom, &[]),
        "设置里的直播间号还在，运行 miyu live on 恢复。"
    );
    for language in ["en", "ja"] {
        let retrying = say(language, Say::AutoRetrying, &["WHY", "6"]);
        assert!(
            retrying.contains("WHY") && retrying.contains('6'),
            "{retrying}"
        );
        for what in [Say::AutoPaused, Say::OffKeepsRoom] {
            let line = say(language, what, &[]);
            assert!(line.contains("miyu live on"), "{line}");
        }
        assert!(!say(language, Say::AutoNoRoom, &[]).is_empty());
    }
}

/// 直播间会话的标题（施工 LV-40 补）：三种语言的模板。
#[test]
fn the_room_title_in_three_languages() {
    assert_eq!(say("zh", Say::RoomTitle, &["90001"]), "直播间 90001");
    assert_eq!(say("en", Say::RoomTitle, &["90001"]), "Live room 90001");
    assert_eq!(say("ja", Say::RoomTitle, &["90001"]), "配信ルーム 90001");
}
