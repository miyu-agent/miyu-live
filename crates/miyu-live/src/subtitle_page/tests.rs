//! 字幕网页和数据文件：转义对、一行、读得回原文；网页只有一个文件、不联网、只用 `textContent`；写进状态目录。

use serde_json::Value;

use super::{PAGE, PAGE_FILE, ensure_page, script};
use crate::testdir::TempDir;

/// 去掉 `miyuSubtitle(` 和 `);`，读回里面的 JSON。
fn read_back(line: &str) -> Value {
    let inner = line
        .strip_prefix("miyuSubtitle(")
        .and_then(|rest| rest.strip_suffix(");"))
        .unwrap_or_default();
    serde_json::from_str(inner).unwrap_or(Value::Null)
}

/// 双引号、反斜杠、换行、`</script>`、U+2028、U+2029：读得回原文，整行没有 `</script`、没有真的换行。
#[test]
fn awkward_text_is_escaped_and_reads_back() {
    let ai = "他说\"好\"，路径 C:\\temp\n下一行</script><b>x</b>\u{2028}\u{2029}末";
    let heard = "#2: </SCRIPT>\r\n\t<!-- 还有 -->";
    let line = script(ai, heard, 7);
    assert!(!line.contains("</script"), "{line}");
    assert!(!line.to_lowercase().contains("</script"), "{line}");
    assert!(!line.contains('<'), "{line}");
    for bad in ['\n', '\r', '\u{2028}', '\u{2029}'] {
        assert!(!line.contains(bad), "{bad:?} in {line}");
    }
    let back = read_back(&line);
    assert_eq!(back["ai"], ai);
    assert_eq!(back["heard"], heard);
    assert_eq!(back["seq"], 7);
    assert_eq!(
        script("", "", 0),
        "miyuSubtitle({\"ai\":\"\",\"heard\":\"\",\"seq\":0});"
    );
}

/// 网页只有一个文件、不联网、往页面里放字只用 `textContent`（弹幕和识别出来的话是别人的字）。
#[test]
fn the_page_is_offline_and_uses_text_content() {
    for banned in ["http", "fetch", "XMLHttpRequest", "innerHTML", "@import"] {
        assert!(!PAGE.contains(banned), "the page mentions {banned}");
    }
    assert!(PAGE.contains("textContent"));
    assert!(PAGE.contains("subtitle.js?t="));
    assert!(PAGE.contains("setInterval(poll, 150)"));
}

/// 包起来的时候写进状态目录，内容和编进去的一样；内容一样的不重写，不一样的换回来。
#[test]
fn the_page_is_written_into_the_state_directory() {
    let dir = TempDir::new("subtitle-page");
    ensure_page(dir.path()).unwrap();
    let path = dir.path().join(PAGE_FILE);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), PAGE);
    assert!(!dir.path().join(format!("{PAGE_FILE}.tmp")).exists());
    let before = std::fs::metadata(&path).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    ensure_page(dir.path()).unwrap();
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        before
    );
    std::fs::write(&path, "old").unwrap();
    ensure_page(dir.path()).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), PAGE);
}
