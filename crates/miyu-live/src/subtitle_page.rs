//! 字幕网页（施工 LV-46）：OBS 的「文本 (`FreeType` 2)」来源把用过的字形存在一张固定大小的贴图里，字号大、中文字多时贴图
//! 满了，新出现的字画不出来；文本文件没有办法解决，所以另外备一个给「浏览器」来源用的网页。
//!
//! - `subtitle.html`：静态的网页，内容编进程序（`package/live/page/subtitle.html`），包起来的时候写进状态目录，内容一样的不重写。
//! - `subtitle.js`：一行 `miyuSubtitle({"ai":…,"heard":…,"seq":N});`，网页每 150 毫秒读一次。`ai`、`heard` 是没有断行的原文，
//!   `seq` 每写一次加一。字符串用 JSON 转义，另外把 `<` 写成 `\u003c`、U+2028、U+2029 写成转义，所以一行里不会出现
//!   `</script`，也没有真的换行。

use std::path::Path;

use serde_json::json;

/// 网页的文件名。
pub const PAGE_FILE: &str = "subtitle.html";
/// 数据的文件名。
pub const SCRIPT_FILE: &str = "subtitle.js";

/// 编进程序的网页。
pub const PAGE: &str = include_str!("../../../package/live/page/subtitle.html");

/// 数据文件的内容：`ai`、`heard` 是没有断行的原文，`seq` 是第几次写。
#[must_use]
pub fn script(ai: &str, heard: &str, seq: u64) -> String {
    let data = json!({"ai": ai, "heard": heard, "seq": seq}).to_string();
    let data = data
        .replace('<', "\\u003c")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    format!("miyuSubtitle({data});")
}

/// 整份写：先写临时文件再改名，读的一方读不到写了一半的。
///
/// # Errors
///
/// 写不进去、改不了名：为什么。
pub fn write_file(dir: &Path, name: &str, text: &str) -> Result<(), String> {
    let temp = dir.join(format!("{name}.tmp"));
    std::fs::write(&temp, text)
        .and_then(|()| std::fs::rename(&temp, dir.join(name)))
        .map_err(|error| format!("{name}: {error}"))
}

/// 把网页写进状态目录；已经有一份一样的就不重写。
///
/// # Errors
///
/// 写不进去：为什么。
pub fn ensure_page(dir: &Path) -> Result<(), String> {
    if std::fs::read_to_string(dir.join(PAGE_FILE)).is_ok_and(|have| have == PAGE) {
        return Ok(());
    }
    write_file(dir, PAGE_FILE, PAGE)
}

#[cfg(test)]
mod tests;
