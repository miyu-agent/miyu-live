//! 二维码的字符画（`miyu live login` 打印在终端里，人直接扫）：一个字符管上下两格，用半块字符。
//!
//! 终端多数是深色底、浅色字，所以反着画：二维码里**浅**的格子画成字符（亮），深的格子留空（底色）。四周留 [`QUIET`]
//! 格白边（二维码的规范要求至少 4 格），白边也画成亮的。

/// 四周留几格白边。
pub const QUIET: usize = 4;

/// 画成几行字。`modules[行][列]` 是 `true` 的是深色。
#[must_use]
pub fn render(modules: &[Vec<bool>]) -> String {
    let size = modules.len();
    let full = size + QUIET * 2;
    // 亮不亮：白边和浅色格子亮。
    let light = |row: usize, col: usize| {
        let inside = |n: usize| n.checked_sub(QUIET).filter(|n| *n < size);
        match (inside(row), inside(col)) {
            (Some(r), Some(c)) => !modules[r].get(c).copied().unwrap_or(false),
            _ => true,
        }
    };
    let mut out = String::new();
    for top in (0..full).step_by(2) {
        for col in 0..full {
            let upper = light(top, col);
            // 行数是单数时最后一行的下半格当底色。
            let lower = top + 1 < full && light(top + 1, col);
            out.push(match (upper, lower) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests;
