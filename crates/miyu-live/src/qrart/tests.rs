//! 字符画：深浅反着画、白边四格、半块字符拼上下两格。

use super::{QUIET, render};

/// 2×2 的格子：左上深、右下深。画出来 10×10 格（含白边）、5 行，每行 10 个字符。
#[test]
fn dark_modules_are_blank_and_the_border_is_light() {
    let modules = vec![vec![true, false], vec![false, true]];
    let art = render(&modules);
    let rows: Vec<Vec<char>> = art.lines().map(|line| line.chars().collect()).collect();
    assert_eq!(rows.len(), 5);
    assert!(rows.iter().all(|row| row.len() == 10));
    // 前两行（四格白边）全亮。
    assert!(rows[..2].iter().flatten().all(|c| *c == '█'));
    // 第三行管第 4、5 格：(4,4) 深、(5,4) 浅 → 下半亮；(4,5) 浅、(5,5) 深 → 上半亮。
    assert_eq!(rows[2][QUIET], '▄');
    assert_eq!(rows[2][QUIET + 1], '▀');
    assert_eq!(rows[2][0], '█');
    assert!(rows[3..].iter().flatten().all(|c| *c == '█'));
}

/// 真的二维码（live-bili 编的）：行数、宽度对得上，深色格子都不是亮的。
#[test]
fn a_real_code_has_the_right_size() {
    let modules = live_bili::qr_modules("https://example.invalid/qr?k=abc").unwrap();
    let size = modules.len();
    let art = render(&modules);
    let lines: Vec<&str> = art.lines().collect();
    assert_eq!(lines.len(), (size + 2 * QUIET).div_ceil(2));
    assert!(
        lines
            .iter()
            .all(|line| line.chars().count() == size + 2 * QUIET)
    );
    // 左上角的定位图案：最外圈深 → 白边以内第一格的上半格不亮。
    let first = lines[QUIET / 2].chars().nth(QUIET).unwrap();
    assert!(first == ' ' || first == '▄', "{first}");
}
