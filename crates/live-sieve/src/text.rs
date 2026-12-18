//! 文字：按「包含、不分大小写」找词，刷屏合并用的归一。全部按字符处理，不按字节。

/// 一组词，按「包含、不分大小写」找。词先去掉首尾空白、转小写；去完是空的词丢掉（不然什么都命中）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Words(Vec<String>);

impl Words {
    pub(crate) fn new(words: &[String]) -> Words {
        Words(
            words
                .iter()
                .map(|word| word.trim().to_lowercase())
                .filter(|word| !word.is_empty())
                .collect(),
        )
    }

    /// `lowered` 是已经转了小写的文字。
    pub(crate) fn hit(&self, lowered: &str) -> bool {
        self.0.iter().any(|word| lowered.contains(word.as_str()))
    }
}

/// 刷屏合并用的归一：全角转半角、转小写，连着重复三次以上的同一个字压成两个，去掉首尾的空白和标点。
/// 整句都是标点（例如「？？？」）时去掉以后就空了，这时只去首尾空白，免得所有只有标点的弹幕并成一句。
pub(crate) fn normalize(text: &str) -> String {
    let folded: Vec<char> = text
        .chars()
        .map(half_width)
        .flat_map(char::to_lowercase)
        .collect();
    let squeezed = squeeze(&folded);
    let stripped = trim(&squeezed, |c| c.is_whitespace() || is_punctuation(c));
    if stripped.is_empty() {
        trim(&squeezed, char::is_whitespace)
    } else {
        stripped
    }
}

/// 带问号（半角、全角）或者包含疑问词。`lowered` 是已经转了小写的文字。
pub(crate) fn is_question(lowered: &str, words: &Words) -> bool {
    lowered.contains('?') || lowered.contains('？') || words.hit(lowered)
}

/// 按字符截。
pub(crate) fn clip(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

/// 全角转半角：全角空格、全角的 ASCII 那一段。
fn half_width(c: char) -> char {
    match c {
        '\u{3000}' => ' ',
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(u32::from(c) - 0xFEE0).unwrap_or(c),
        _ => c,
    }
}

/// 连着重复三次以上的同一个字压成两个。
fn squeeze(chars: &[char]) -> Vec<char> {
    let mut out: Vec<char> = Vec::with_capacity(chars.len());
    for &c in chars {
        let len = out.len();
        if len >= 2 && out[len - 1] == c && out[len - 2] == c {
            continue;
        }
        out.push(c);
    }
    out
}

/// 去掉首尾满足 `strip` 的字。
fn trim(chars: &[char], strip: impl Fn(char) -> bool) -> String {
    let start = chars.iter().position(|&c| !strip(c));
    let end = chars.iter().rposition(|&c| !strip(c));
    match (start, end) {
        (Some(start), Some(end)) => chars[start..=end].iter().collect(),
        _ => String::new(),
    }
}

/// 标点：ASCII 的、拉丁补充里的几个、通用标点、中日韩标点、竖排和小写变体、半角的中日韩标点。
fn is_punctuation(c: char) -> bool {
    c.is_ascii_punctuation()
        || matches!(
            c,
            '\u{00A1}'
                | '\u{00A7}'
                | '\u{00AB}'
                | '\u{00B6}'
                | '\u{00B7}'
                | '\u{00BB}'
                | '\u{00BF}'
                | '\u{2010}'..='\u{2027}'
                | '\u{2030}'..='\u{205E}'
                | '\u{3001}'..='\u{3003}'
                | '\u{3008}'..='\u{3011}'
                | '\u{3014}'..='\u{301F}'
                | '\u{30FB}'
                | '\u{FE10}'..='\u{FE19}'
                | '\u{FE30}'..='\u{FE6B}'
                | '\u{FF5F}'..='\u{FF65}'
        )
}

#[cfg(test)]
mod tests;
