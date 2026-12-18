//! 字幕断行（施工 LV-44 戊）：OBS 的文本来源对中文的自动换行不可靠，字幕文件由直播包自己照宽度断好再写。纯函数，不碰
//! 磁盘。
//!
//! - 宽度照显示的格数算：中日韩文字、假名、谚文、全角标点算 2 格，别的算 1 格（[`columns`]）；一行最多 `width × 2` 格
//!   （`width` 是设置里的「每行最多多少个汉字」，0 是不断行）。
//! - 到了上限就断；上限以前 8 格以内有空格或者句读（，。！？、；：,.!?;:）的，在它后面断。
//! - 一个英文单词、一串数字（连着的字母、数字）不从中间断开；一个词自己就超过一行的，只好切开。
//! - 收尾的标点（句读、右括号、右引号）不放行首：要另起一行时，下一个字是收尾标点的，留在这一行末尾，这一行因此可以
//!   超出上限（连着几个收尾标点的一起留下）；超出只许因为这一条。
//! - 行首、行尾不留空格；原来就有的换行照留，每一段各自断。

/// 「上限以前多少格以内」有空格、句读就在它后面断。
pub const LOOK_BACK: usize = 8;

/// 句读：在它后面可以断。
const STOPS: &[char] = &[
    '，', '。', '！', '？', '、', '；', '：', ',', '.', '!', '?', ';', ':',
];

/// 收尾的标点：句读，加上右括号、右引号；不放行首。
const CLOSERS: &[char] = &['）', '」', '』', '】', '》', '〉', '”', '’', ')', ']'];

/// 一个字占几格：中日韩文字、假名、谚文、全角标点算 2，别的算 1。
#[must_use]
pub fn columns(c: char) -> usize {
    let wide = matches!(c as u32,
        0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6);
    if wide { 2 } else { 1 }
}

/// 断开的最小单位：一个词（连着的 ASCII 字母、数字），或者别的一个字。
#[derive(Debug, Clone)]
struct Unit {
    text: String,
    cols: usize,
}

impl Unit {
    fn is_space(&self) -> bool {
        self.text.chars().all(char::is_whitespace)
    }

    fn is_closing(&self) -> bool {
        !self.is_space()
            && self
                .text
                .chars()
                .all(|c| STOPS.contains(&c) || CLOSERS.contains(&c))
    }

    fn is_stop(&self) -> bool {
        self.is_space() || self.text.chars().all(|c| STOPS.contains(&c))
    }
}

fn units(text: &str) -> Vec<Unit> {
    let mut out: Vec<Unit> = Vec::new();
    let mut word = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            word.push(c);
            continue;
        }
        if !word.is_empty() {
            out.push(Unit {
                cols: word.len(),
                text: std::mem::take(&mut word),
            });
        }
        out.push(Unit {
            text: c.to_string(),
            cols: columns(c),
        });
    }
    if !word.is_empty() {
        out.push(Unit {
            cols: word.len(),
            text: word,
        });
    }
    out
}

fn cols(line: &[Unit]) -> usize {
    line.iter().map(|unit| unit.cols).sum()
}

/// 一行收尾：去掉两头的空格，拼成字。
fn finish(line: &[Unit], lines: &mut Vec<String>) {
    let text: String = line.iter().map(|unit| unit.text.as_str()).collect();
    lines.push(text.trim().to_string());
}

/// 一段（没有换行的）断成几行。
fn wrap_paragraph(text: &str, limit: usize, lines: &mut Vec<String>) {
    let mut line: Vec<Unit> = Vec::new();
    for unit in units(text) {
        if line.is_empty() && unit.is_space() {
            continue;
        }
        if cols(&line) + unit.cols <= limit {
            line.push(unit);
            continue;
        }
        if unit.is_space() {
            finish(&line, lines);
            line.clear();
            continue;
        }
        // 收尾的标点不放行首：留在这一行末尾，哪怕超出上限。
        if unit.is_closing() {
            line.push(unit);
            continue;
        }
        // 上限以前 8 格以内的空格、句读：在它后面断，后面的挪到下一行。
        let mut used = 0;
        let mut cut = None;
        for (index, done) in line.iter().enumerate() {
            used += done.cols;
            if done.is_stop() && used + LOOK_BACK >= limit {
                cut = Some(index + 1);
            }
        }
        // 在句读后面断时，紧跟着的收尾标点（如「。」」）也留在这一行。
        if let Some(at) = cut.as_mut() {
            while line.get(*at).is_some_and(Unit::is_closing) {
                *at += 1;
            }
        }
        let rest = match cut {
            Some(at) if at < line.len() => line.split_off(at),
            _ => Vec::new(),
        };
        finish(&line, lines);
        line = rest.into_iter().skip_while(Unit::is_space).collect();
        if unit.cols > limit {
            // 一个词自己就超过一行：只好一个字一个字地切。
            if !line.is_empty() {
                finish(&line, lines);
                line.clear();
            }
            for c in unit.text.chars() {
                if cols(&line) + 1 > limit {
                    finish(&line, lines);
                    line.clear();
                }
                line.push(Unit {
                    text: c.to_string(),
                    cols: 1,
                });
            }
        } else if cols(&line) + unit.cols <= limit {
            line.push(unit);
        } else {
            finish(&line, lines);
            line = vec![unit];
        }
    }
    if !line.is_empty() {
        finish(&line, lines);
    }
}

/// 照「每行最多 `width` 个汉字的宽度」断行；`width` 是 0 的原样交回。
#[must_use]
pub fn wrap(text: &str, width: u64) -> String {
    if width == 0 || text.is_empty() {
        return text.to_string();
    }
    let limit = usize::try_from(width)
        .unwrap_or(usize::MAX / 2)
        .saturating_mul(2);
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let before = lines.len();
        wrap_paragraph(paragraph, limit, &mut lines);
        if lines.len() == before {
            lines.push(String::new());
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests;
