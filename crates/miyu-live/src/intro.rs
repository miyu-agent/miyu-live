//! 直播的说明记到了哪一版（施工 LV-39）：状态目录的 `intro.json`，一个会话一项，值是记进去的那一段说明的指纹。
//!
//! 核心的 `session.note` 同一个 kind 只往后追加、换不掉旧的，所以说明换了版本以后，已经造好的会话里留的是旧的一段。
//! 找回会话时拿这里记的指纹和现在的说明比：不一样的（包括以前的程序造的、这里没有记过的）再记一次现在的这一段，
//! 排在后面的是新的。没有状态目录时记不了，照旧只在新造的时候记。
//!
//! 带着 `keep` 记进去、核心收了的（[`crate::standing`]），指纹后面跟 [`KEPT`]（施工 LV-74）：包重新起来以后还知道压缩、清空
//! 以后核心自己补，不再补一份。

use std::path::Path;

use serde_json::{Map, Value};

use crate::words::INTRO;

/// 文件名。
pub const FILE: &str = "intro.json";
/// 跟在指纹后面：是带着 `keep` 记的。
const KEPT: &str = " keep";

/// 现在这一段说明的指纹：FNV-1a 64 位，十六进制。版本照原文认：原文换了一版（第九版，施工 LV-77），指纹跟着换，记着
/// 以前哪一版的都补记。
#[must_use]
pub fn mark() -> String {
    fingerprint(INTRO)
}

fn fingerprint(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn read(dir: &Path) -> Map<String, Value> {
    std::fs::read_to_string(dir.join(FILE))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default()
}

/// 这个会话里记着的是不是现在的这一段。没有状态目录时当作是（没法记，不能每次开都补记一遍）。
#[must_use]
pub fn current(dir: Option<&Path>, session: &str) -> bool {
    let Some(dir) = dir else {
        return true;
    };
    let all = read(dir);
    let noted = all.get(session).and_then(Value::as_str);
    noted.is_some_and(|noted| noted.strip_suffix(KEPT).unwrap_or(noted) == mark())
}

/// 这个会话里记着的是现在的这一段，并且是带着 `keep` 记进去的。
#[must_use]
pub fn kept(dir: Option<&Path>, session: &str) -> bool {
    let Some(dir) = dir else {
        return false;
    };
    let all = read(dir);
    let noted = all.get(session).and_then(Value::as_str);
    noted.and_then(|noted| noted.strip_suffix(KEPT)) == Some(mark().as_str())
}

/// 记下：这个会话里记了现在的这一段，`kept` 是带着 `keep` 记的。写不成的不报错（下一次开会再补记一遍，不碍事）。
pub fn record(dir: Option<&Path>, session: &str, kept: bool) {
    let Some(dir) = dir else {
        return;
    };
    let mut all = read(dir);
    let noted = if kept { mark() + KEPT } else { mark() };
    all.insert(session.to_string(), Value::String(noted));
    let temp = dir.join(format!("{FILE}.tmp"));
    if std::fs::write(&temp, Value::Object(all).to_string()).is_ok() {
        let _ = std::fs::rename(&temp, dir.join(FILE));
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::settings::Settings;
    use crate::testdir::TempDir;
    use crate::testing::{calls, rig};

    fn notes(core: &miyu_ext::FakeCore) -> usize {
        calls(core)
            .iter()
            .filter(|(method, _)| method == "session.note")
            .count()
    }

    /// 以前的程序造的会话（找回的、这里没有记过）：补记一次现在的说明；再开一次不再记。
    #[test]
    fn a_found_session_without_a_record_gets_the_current_intro_once() {
        let (core, client) = rig();
        core.answer("venue.session", |_| {
            Ok(json!({"session": "s1", "created": false}))
        });
        let dir = TempDir::new("intro-found");
        let settings = Settings::default();
        let standing = crate::standing::Standing::default();
        crate::scene::open(&client, 90001, &settings, Some(dir.path()), &standing).unwrap();
        assert_eq!(notes(&core), 1);
        let noted = calls(&core)
            .into_iter()
            .find(|(method, _)| method == "session.note")
            .unwrap();
        assert_eq!(noted.1["facts"][0]["text"], INTRO);
        assert!(current(Some(dir.path()), "s1"));
        crate::scene::open(&client, 90001, &settings, Some(dir.path()), &standing).unwrap();
        assert_eq!(notes(&core), 1);
    }

    /// 记着的是别的一版：补记。新造的：记一次，并且记下指纹。没有状态目录、找回的：不记（照旧）。
    #[test]
    fn another_version_is_noted_again_and_no_state_dir_keeps_the_old_rule() {
        let (core, client) = rig();
        let dir = TempDir::new("intro-version");
        let settings = Settings::default();
        let standing = crate::standing::Standing::default();
        crate::scene::open(&client, 90001, &settings, Some(dir.path()), &standing).unwrap();
        assert_eq!(notes(&core), 1);
        assert!(current(Some(dir.path()), "s1"));
        core.answer("venue.session", |_| {
            Ok(json!({"session": "s1", "created": false}))
        });
        std::fs::write(dir.path().join(FILE), r#"{"s1":"0000000000000000"}"#).unwrap();
        assert!(!current(Some(dir.path()), "s1"));
        crate::scene::open(&client, 90001, &settings, Some(dir.path()), &standing).unwrap();
        assert_eq!(notes(&core), 2);
        crate::scene::open(&client, 90001, &settings, None, &standing).unwrap();
        assert_eq!(notes(&core), 2);
    }

    /// 会话里记着第八版（施工 LV-71 的原文，带着 `keep` 记的）的：开的时候补记第九版一次、照样带 `keep`（核心照同一种最近的那一
    /// 块，常驻的就换成了第九版），再开不补；记着第九版的不补（施工 LV-77）。
    #[test]
    fn a_session_with_the_eighth_version_gets_the_ninth_once() {
        let lv71 = include_str!("../../../docs/construction/LV-71-主播回过的弹幕不用再回.md");
        let eighth = lv71
            .split("\n## 第八版全文\n\n```text\n")
            .nth(1)
            .and_then(|rest| rest.split("\n```\n").next())
            .unwrap();
        assert_ne!(eighth, INTRO);
        let (core, client) = rig();
        core.answer("venue.session", |_| {
            Ok(json!({"session": "s1", "created": false}))
        });
        let dir = TempDir::new("intro-eighth");
        let marks = json!({"s1": fingerprint(eighth) + KEPT, "s2": mark()});
        std::fs::write(dir.path().join(FILE), marks.to_string()).unwrap();
        let settings = Settings::default();
        let standing = crate::standing::Standing::default();
        crate::scene::open(&client, 90001, &settings, Some(dir.path()), &standing).unwrap();
        let noted: Vec<_> = calls(&core)
            .into_iter()
            .filter(|(method, _)| method == "session.note")
            .collect();
        assert_eq!(noted.len(), 1);
        assert_eq!(noted[0].1["session"], "s1");
        assert_eq!(
            noted[0].1["facts"],
            json!([{"kind": "live", "text": INTRO, "keep": true}])
        );
        assert!(kept(Some(dir.path()), "s1"));
        crate::scene::open(&client, 90001, &settings, Some(dir.path()), &standing).unwrap();
        assert_eq!(notes(&core), 1);
        core.answer("venue.session", |_| {
            Ok(json!({"session": "s2", "created": false}))
        });
        crate::scene::open(&client, 90002, &settings, Some(dir.path()), &standing).unwrap();
        assert_eq!(notes(&core), 1, "the ninth version is not noted again");
    }
}
