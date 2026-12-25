//! 读清单的测试接着 `manifest.rs`：发版要的几格（施工 LV-58 甲）。名字、命令的说明里没有「不发布」这类字（三种语言），
//! 写了源码仓库 `upstream`，依赖提供对话引擎的语音助手并且带版本下限，最低核心版本是逐项查过的那一个。

use super::{manifest, quoted};

/// 最低核心版本（施工 LV-61 丙）：`judge.effort` 的 `type = "effort"`（核心 PC-5）和场所会话里的 `subagent`（核心 VL-4）
/// 都随 2026.12.3 发布；写 2026.12.4 是因为它修了自带界面升级的缺陷（核心的维护者建议）。施工 LV-58 甲查过的别的写法最晚的是 `[connection]` 的 `owner`、`sessions`（核心 VL-1，
/// `v2026.12.1-rc.1`）。
const MIYU: &str = "2026.12.4";

/// 这一版（施工 LV-71）。
const VERSION: &str = "0.1.5";

/// 依赖：总线上的 `conversation` 由语音助手提供，0.1.8 起只在主线上写（语音仓库施工 LV-60），0.1.10 起普通弹幕先让主播
/// 回、轮到 AI 说了才写（语音仓库施工 LV-70）。
const DEPENDS: &str = r#"["voice-assistant>=0.1.11"]"#;

/// 源码仓库。
const UPSTREAM: &str = "https://github.com/miyu-agent/miyu-live";

/// 以前写在名字、说明里的「不发布」，三种语言。
const UNRELEASED: [&str; 3] = ["不发布", "not released", "非公開"];

#[test]
fn the_manifest_is_ready_for_release() {
    let all = manifest();
    let table = |head: &str| {
        all.iter()
            .find(|table| table.head == head)
            .unwrap_or_else(|| panic!("no [{head}]"))
    };
    let package = table("package");
    assert_eq!(package.get("miyu"), Some(quoted(MIYU).as_str()));
    assert_eq!(package.get("version"), Some(quoted(VERSION).as_str()));
    assert_eq!(package.get("upstream"), Some(quoted(UPSTREAM).as_str()));
    assert_eq!(package.zh("name"), "AI 在 B 站直播");
    let command = table("command");
    assert_eq!(command.zh("about"), "把直播间接进对话");
    for (head, key) in [
        ("package", "name"),
        ("package", "summary"),
        ("command", "about"),
    ] {
        let value = table(head).get(key).unwrap();
        for word in UNRELEASED {
            assert!(!value.contains(word), "[{head}] {key}: {value}");
        }
    }
    // 对话引擎调的两个方法：推事件、要画面（施工 LV-80）。
    let export = table("export");
    assert_eq!(export.get("provides"), Some("[\"stage\"]"));
    assert_eq!(
        export.get("methods"),
        Some("[\"stage.event\", \"stage.look\"]")
    );
    let depends = table("depends");
    assert_eq!(depends.get("packages"), Some(DEPENDS));
    assert_eq!(depends.keys.len(), 1, "only packages");
}

/// 整份清单（注释也算）都不再说「不发布」：正式包从软件源装。
#[test]
fn no_line_says_it_is_not_released() {
    let text = std::fs::read_to_string(super::MANIFEST).unwrap();
    for word in UNRELEASED {
        assert!(!text.contains(word), "{word}");
    }
}
