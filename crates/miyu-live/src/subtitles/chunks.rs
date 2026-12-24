//! AI 的一句切成几小段、各自什么时候出（施工 LV-78）：字幕跟着语音一小段一小段换。纯函数，不碰时钟、磁盘。
//!
//! **切**（[`split`]）：先在标点后面切；一段还是太宽的，再在里面切，尽量两边差不多宽、切在空格和中英文交界处，不切开英文
//! 单词、网址、版本号、数字和它的单位；太短的和旁边的并起来。宽度照 [`crate::wrap::columns`] 数，不算两头去掉的标点。
//! 切出来的几段照先后接起来就是原文。显示的时候（[`shown`]）去掉两头的空白和「，。、；：」，留着「？！…」和引号。
//!
//! **时刻**（[`timeline`]）：引擎只说这一句一共念多久，没说念到哪个字，所以照字的分量分：汉字、数字一个音节，英文照字母数
//! 估，标点是停顿。下面的系数是拿离线合成的十句话量过调的（数在施工单里）。

use crate::wrap::columns;

/// 一段最多多宽：16 个汉字（两个英文字母算一个）。设置里的 `subtitle.width` 比它小的照设置。
pub const WIDEST: u64 = 16;
/// 不到这么宽的算太短，和旁边的并起来：4 个汉字，这里是格数。
const SHORT_COLS: usize = 8;
/// 在一段里面切的时候，不是空格、中英文交界的地方，当作离想切的地方还远这么多格。
const PLAIN_COST: usize = 6;

/// 每一段至少显示多久。
pub const LEAST_MS: u64 = 500;
/// 引擎没说念多久的，一个音节照这么久算。
const SYLLABLE_MS: u64 = 250;

// 字的分量，单位是百分之一个音节。
/// 一个汉字、假名、谚文，一位数字，数字里念出来的「点」，全大写的缩写的一个字母。
const SYLLABLE: u64 = 100;
/// 英文单词的一个字母；一个单词至少一个音节。
const LETTER: u64 = 45;
/// 句中的标点（，、；：）的停顿，连同前面那个字拖长的。
const PAUSE: u64 = 200;
/// 句末的标点（。！？…），同上。
const STOP: u64 = 130;

/// 句中的标点。
const PAUSES: &[char] = &['，', '、', '；', '：', ',', ';', ':'];
/// 句末的标点。
const STOPS: &[char] = &['。', '！', '？', '…', '.', '!', '?'];
/// 显示的时候两头去掉的。
const QUIET: &[char] = &['，', '。', '、', '；', '：', ',', '.', ';', ':'];
/// 右括号、右引号：不放在一段的开头。
const CLOSERS: &[char] = &['）', '」', '』', '】', '》', '〉', '”', '’', ')', ']'];
/// 左括号、左引号：不放在一段的末尾。
const OPENERS: &[char] = &['（', '「', '『', '【', '《', '〈', '“', '‘', '(', '['];
/// 夹在字母、数字中间时不切的：网址、版本号、时刻、小数、`don't`。
const JOINTS: &[char] = &[
    '.', '-', '_', '/', ':', '@', '\'', '’', '&', '=', '?', '~', '+', '#', '%', ',', '：',
];
/// 紧跟在数字后面、和它不分开的单位。长的在前面。
const UNITS: &[&str] = &[
    "分钟", "小时", "毫秒", "公里", "公斤", "厘米", "毫米", "平方", "块钱", "个月", "万", "亿",
    "千", "百", "年", "月", "日", "号", "点", "分", "秒", "时", "天", "周", "岁", "个", "位", "条",
    "只", "台", "张", "次", "遍", "句", "字", "块", "元", "倍", "层", "楼", "度", "集", "期", "版",
    "步", "款", "部", "篇", "页", "行", "列", "米", "斤", "克", "吨", "升", "名", "人", "家", "种",
    "轮", "局", "关", "级", "下",
];

/// 不切开的最小单位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// 英文单词、数字、网址（连着的单位也在里面）。
    Word,
    /// 空白。
    Space,
    /// 标点：可以在它后面切。
    Stop,
    /// 别的一个字。
    Other,
}

#[derive(Debug, Clone, Copy)]
struct Atom<'a> {
    text: &'a str,
    kind: Kind,
}

/// 从 `rest` 开头的一个英文单词、数字、网址有多长（字节）。数字后面的单位算在里面。
fn word_len(rest: &str) -> usize {
    let mut end = 0;
    loop {
        let tail = &rest[end..];
        let run = tail
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(tail.len());
        end += run;
        let tail = &rest[end..];
        let joints = tail
            .find(|c: char| !JOINTS.contains(&c))
            .unwrap_or(tail.len());
        let next = tail[joints..].chars().next();
        if joints == 0 || !next.is_some_and(|c| c.is_ascii_alphanumeric()) {
            break;
        }
        // 半角的逗号、全角的冒号只有夹在数字中间才连着（`1,000`、`3：30`）。
        let digits = rest[..end].ends_with(|c: char| c.is_ascii_digit())
            && next.is_some_and(|c| c.is_ascii_digit());
        if tail[..joints].contains([',', '：']) && !digits {
            break;
        }
        end += joints;
    }
    // `50%`、`C++`、`C#`、网址末尾的 `/`。
    let tail = &rest[end..];
    end += tail
        .find(|c: char| !matches!(c, '%' | '+' | '#' | '/'))
        .unwrap_or(tail.len());
    if !rest[..end].ends_with(|c: char| c.is_ascii_digit()) {
        return end;
    }
    let tail = &rest[end..];
    let unit = tail.strip_prefix(' ').unwrap_or(tail);
    let space = tail.len() - unit.len();
    if let Some(found) = UNITS.iter().find(|one| unit.starts_with(**one)) {
        return end + space + found.len();
    }
    // `18 GB`、`3 ms`：三个字母以内的当单位。
    let letters = unit
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(unit.len());
    if space > 0 && (1..=3).contains(&letters) {
        return end + space + letters;
    }
    end
}

/// 从 `rest` 开头的标点能不能在它后面切：全角的都能；半角的后面要跟着空白、收尾的标点，或者就到头了。连着的标点、紧跟的
/// 右引号、后面的空白都算进来，交回一共多长（字节）；不能切的是 `None`。
fn stop_len(rest: &str) -> Option<usize> {
    let is_mark = |c: char| PAUSES.contains(&c) || STOPS.contains(&c);
    let run = rest.find(|c| !is_mark(c)).unwrap_or(rest.len());
    if run == 0 {
        return None;
    }
    let after = &rest[run..];
    let closing = after
        .find(|c| !is_mark(c) && !CLOSERS.contains(&c))
        .unwrap_or(after.len());
    let end = run + closing;
    let spaces = rest[end..].len() - rest[end..].trim_start().len();
    let wide = rest[..run].contains(|c: char| !c.is_ascii());
    (wide || spaces > 0 || end == rest.len()).then_some(end + spaces)
}

fn atoms(text: &str) -> Vec<Atom<'_>> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        // `第 3 集` 的「第」跟着数字走。
        let ordinal = rest
            .strip_prefix('第')
            .filter(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
        let (len, kind) = if let Some(number) = ordinal {
            (c.len_utf8() + word_len(number), Kind::Word)
        } else if c.is_ascii_alphanumeric() {
            (word_len(rest), Kind::Word)
        } else if c.is_whitespace() {
            (rest.len() - rest.trim_start().len(), Kind::Space)
        } else if let Some(len) = stop_len(rest) {
            (len, Kind::Stop)
        } else {
            (c.len_utf8(), Kind::Other)
        };
        out.push(Atom {
            text: &rest[..len],
            kind,
        });
        at += len;
    }
    out
}

/// 显示的样子：去掉两头的空白和「，。、；：」；`...` 这种省略号留着。
#[must_use]
pub fn shown(piece: &str) -> &str {
    let quiet = |c: char| c.is_whitespace() || QUIET.contains(&c);
    let front = piece.trim_start_matches(quiet);
    let text = front.trim_end();
    if text.ends_with("..") {
        return text;
    }
    front.trim_end_matches(quiet)
}

fn cols(piece: &str) -> usize {
    shown(piece).chars().map(columns).sum()
}

/// 在 `atoms[at]` 前面切好不好：不能切的是 `None`；空格后面、中英文交界是 0，别的是 [`PLAIN_COST`]。
fn cost(atoms: &[Atom<'_>], at: usize) -> Option<usize> {
    let (before, after) = (atoms[at - 1], atoms[at]);
    let closing = after.text.starts_with(CLOSERS);
    if closing || matches!(after.kind, Kind::Space | Kind::Stop) || before.text.ends_with(OPENERS) {
        return None;
    }
    let edge =
        before.kind == Kind::Space || (before.kind == Kind::Word) != (after.kind == Kind::Word);
    Some(if edge { 0 } else { PLAIN_COST })
}

/// 太宽的一段（`atoms` 接起来的）切到每段不超过 `limit` 格，接在 `out` 后面。
fn squeeze(mut atoms: &[Atom<'_>], limit: usize, out: &mut Vec<String>) {
    let join = |atoms: &[Atom<'_>]| -> String { atoms.iter().map(|atom| atom.text).collect() };
    while !atoms.is_empty() {
        let whole = join(atoms);
        let total = cols(&whole);
        if total <= limit {
            out.push(whole);
            return;
        }
        let ideal = total / total.div_ceil(limit);
        let best = (1..atoms.len())
            .map(|at| (at, cols(&join(&atoms[..at]))))
            .take_while(|(_, wide)| *wide <= limit)
            .filter(|(_, wide)| *wide > 0)
            .filter_map(|(at, wide)| Some((wide.abs_diff(ideal) + cost(atoms, at)?, at)))
            .min();
        if let Some((_, at)) = best {
            out.push(join(&atoms[..at]));
            atoms = &atoms[at..];
            continue;
        }
        // 没有能切的地方（一个网址就超过一段）：只好一个字一个字地数到放不下为止。
        let mut end = whole.len();
        for (at, c) in whole.char_indices() {
            if cols(&whole[..at + c.len_utf8()]) > limit {
                end = at;
                break;
            }
        }
        out.push(whole[..end].to_string());
        for piece in split_plain(&whole[end..], limit) {
            out.push(piece);
        }
        return;
    }
}

/// 不并短的：标点后面切，太宽的再切。
fn split_plain(text: &str, limit: usize) -> Vec<String> {
    let atoms = atoms(text);
    let mut out = Vec::new();
    for part in atoms.split_inclusive(|atom| atom.kind == Kind::Stop) {
        squeeze(part, limit, &mut out);
    }
    out
}

/// 把一句切成几段，照先后接起来就是原文；每段显示出来不超过 `width` 个汉字宽（0 照 [`WIDEST`]，比它大的也照它）。
#[must_use]
pub fn split(text: &str, width: u64) -> Vec<String> {
    let width = if width == 0 {
        WIDEST
    } else {
        width.min(WIDEST)
    };
    let limit = usize::try_from(width).unwrap_or(1).saturating_mul(2);
    let mut out: Vec<String> = Vec::new();
    for piece in split_plain(text, limit) {
        // 只剩标点的不单独成段；太短的并进后一段，并不下的并进前一段。
        if let Some(last) = out.last_mut()
            && (cols(last) < SHORT_COLS || cols(&piece) == 0)
            && cols(&format!("{last}{piece}")) <= limit
        {
            last.push_str(&piece);
            continue;
        }
        settle(&mut out, limit);
        out.push(piece);
    }
    settle(&mut out, limit);
    out
}

/// 最后一段太短的，前一段放得下就并进去。
fn settle(out: &mut Vec<String>, limit: usize) {
    let Some(last) = out.pop() else {
        return;
    };
    match out.last_mut() {
        Some(before) if cols(&last) < SHORT_COLS && cols(&format!("{before}{last}")) <= limit => {
            before.push_str(&last);
        }
        _ => out.push(last),
    }
}

/// 念 `text` 有多少分量（百分之一个音节）。
fn weight(text: &str) -> u64 {
    let chars: Vec<char> = text.chars().collect();
    let mut sum = 0;
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        let run = |same: &dyn Fn(char) -> bool| {
            chars[at..]
                .iter()
                .position(|c| !same(*c))
                .unwrap_or(chars.len() - at)
        };
        let letter = |c: char| c.is_alphabetic() && columns(c) == 1;
        let mark = |c: char| PAUSES.contains(&c) || STOPS.contains(&c);
        let mut len = 1;
        if letter(c) {
            len = run(&letter);
            let letters = u64::try_from(len).unwrap_or(u64::MAX);
            let spelled = chars[at..at + len].iter().all(|c| c.is_uppercase());
            sum += if spelled {
                letters * SYLLABLE
            } else {
                (letters * LETTER).max(SYLLABLE)
            };
        } else if c.is_alphanumeric() {
            sum += SYLLABLE;
        } else if mark(c) {
            len = run(&mark);
            let before = at.checked_sub(1).and_then(|at| chars.get(at));
            let after = chars.get(at + len);
            // 网址、版本号、小数中间的，不是停顿。
            let inside = before.is_some_and(char::is_ascii_alphanumeric)
                && after.is_some_and(char::is_ascii_alphanumeric);
            let digits =
                before.is_some_and(char::is_ascii_digit) && after.is_some_and(char::is_ascii_digit);
            sum += if inside && digits && c == '.' {
                SYLLABLE
            } else if inside {
                0
            } else if chars[at..at + len].iter().any(|c| STOPS.contains(c)) {
                STOP
            } else {
                PAUSE
            };
        }
        at += len;
    }
    sum
}

/// 一句切成几段、各自从开始念起多少毫秒出来：第一段是 0，后面的照前面念过的分量分 `duration`（引擎没说的照音节数估）；
/// 每段至少 [`LEAST_MS`]，不够的把后面的往后推。
#[must_use]
pub fn timeline(text: &str, width: u64, duration: Option<u64>) -> Vec<(u64, String)> {
    let pieces = split(text, width);
    let weights: Vec<u64> = pieces.iter().map(|piece| weight(piece)).collect();
    let total = weights.iter().sum::<u64>().max(1);
    let duration = duration.unwrap_or(total.saturating_mul(SYLLABLE_MS) / SYLLABLE);
    let (mut done, mut least) = (0, 0);
    pieces
        .iter()
        .zip(weights)
        .map(|(piece, weight)| {
            let share = u128::from(duration) * u128::from(done) / u128::from(total);
            let at = u64::try_from(share).unwrap_or(u64::MAX).max(least);
            done += weight;
            least = at.saturating_add(LEAST_MS);
            (at, shown(piece).to_string())
        })
        .collect()
}

#[cfg(test)]
mod tests;
