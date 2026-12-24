//! 比有没有变：什么算变了、什么不算。画面是手画的灰度，一格一格写。

use super::Thumb;

/// 暗底的画面，64 格宽、40 格高。
const WIDTH: usize = 64;
const DARK: u8 = 30;

/// 一张暗底的画面，照 `marks` 从左上角起印上几个图案：一行一行的，`#` 是亮的，`o` 是半亮的。
fn picture(marks: &[(usize, usize, &str)]) -> Thumb {
    let mut cells = vec![DARK; WIDTH * 40];
    for (left, top, mark) in marks {
        for (y, row) in mark.lines().enumerate() {
            for (x, c) in row.chars().enumerate() {
                match c {
                    '#' => cells[(top + y) * WIDTH + left + x] = 230,
                    'o' => cells[(top + y) * WIDTH + left + x] = 130,
                    _ => {}
                }
            }
        }
    }
    Thumb {
        width: WIDTH,
        cells,
    }
}

/// 鼠标：缩小以后大概这个样子。
const POINTER: &str = "#\n##\n###\n##o\no.#";

#[test]
fn the_same_picture_is_still() {
    let one = picture(&[(5, 5, "###o\n#..#")]);
    assert!(one.still(&one));
}

/// 一个数字、一行字、一条很淡的提示：都算变了。两格、差得很少的不算；隔得很开的零星几格不算。
#[test]
fn a_small_change_counts() {
    let before = picture(&[(10, 10, "#o#\n.#.\n#o#")]);
    let digit = picture(&[(10, 10, "#o#\n##.\n.o.")]);
    assert!(!before.still(&digit));
    let line = picture(&[(10, 10, "#o#\n.#.\n#o#"), (10, 20, "o#o##o#.#o##")]);
    assert!(!before.still(&line));
    let mut faint = before.clone();
    for cell in &mut faint.cells[30 * WIDTH + 40..30 * WIDTH + 60] {
        *cell += 10;
    }
    assert!(!before.still(&faint));
    let mut fainter = before.clone();
    for cell in &mut fainter.cells {
        *cell += 9;
    }
    assert!(before.still(&fainter));
    assert!(before.still(&picture(&[(10, 10, "#o#\n.#.\n#o#"), (40, 20, "##")])));
    let scattered = picture(&[
        (10, 10, "#o#\n.#.\n#o#"),
        (30, 5, "#"),
        (40, 15, "#"),
        (50, 25, "#"),
    ]);
    assert!(before.still(&scattered));
}

/// 只是鼠标挪了地方：不算变，两处差一点点也认得。挪了鼠标又改了字的、多出来一个鼠标的、挪到旁边叠着的、两处样子不一样的，
/// 都算变了。
#[test]
fn only_the_pointer_moving_does_not_count() {
    let word = (3, 30, "#o##.#o#");
    let before = picture(&[word, (10, 8, POINTER)]);
    assert!(before.still(&picture(&[word, (40, 20, POINTER)])));
    let blurred = "#\n##\n###\n###\no.#";
    assert!(before.still(&picture(&[word, (40, 20, blurred)])));
    assert!(!before.still(&picture(&[(3, 30, "#o##.#o#.###"), (40, 20, POINTER)])));
    assert!(!before.still(&picture(&[word, (10, 8, POINTER), (40, 20, POINTER)])));
    assert!(!before.still(&picture(&[word, (12, 9, POINTER)])));
    assert!(!before.still(&picture(&[word, (40, 20, "..#\n..#\n###\n#..\n#..")])));
}

/// 两处各改了一个字，大小差不多：不当成鼠标。很大的一块挪了地方（窗口）也算变了。
#[test]
fn two_small_edits_or_a_moved_window_count() {
    let before = picture(&[(10, 10, "##.\n.#.\n.##"), (40, 25, "#.#\n###\n..#")]);
    let after = picture(&[(10, 10, "##.\n..#\n##."), (40, 25, "###\n#..\n###")]);
    assert!(!before.still(&after));
    let window = "################\n".repeat(16);
    let before = picture(&[(2, 2, &window)]);
    assert!(!before.still(&picture(&[(40, 20, &window)])));
}

/// 靠边的也数得对，大小不一样的算变了，读不懂的没有。
#[test]
fn edges_and_sizes() {
    let before = picture(&[]);
    assert!(!before.still(&picture(&[(61, 37, "###\n###\n###")])));
    assert!(
        before.still(&before) && picture(&[(0, 0, POINTER)]).still(&picture(&[(61, 35, POINTER)]))
    );
    let small = Thumb {
        width: 2,
        cells: vec![DARK; 4],
    };
    assert!(!before.still(&small));
    assert!(Thumb::from_jpeg(b"not a jpeg").is_none());
}
