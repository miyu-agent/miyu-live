//! 比画面有没有变（施工 LV-80）：给模型看的那一张 JPEG 换成灰度、长宽各缩一半，一格一格比。比的就是模型看得到的，不另向
//! OBS 要一张小的：显卡直接缩得很小会漏掉细的笔画，改一个字母都看不出来。
//!
//! 画面没动的话，OBS 两次给的一模一样，所以判得很严：有几个挨着的格子变了就算变了，改一个数字、弹出一条提示都算。
//! 只放过一种：鼠标挪了地方。它正好是两小块，一块里少掉的样子和另一块里多出来的一样（[`moved`]）；认不准的当变了。

use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

/// 一格差到这么多（0 到 255）算变了；JPEG 在变了的地方旁边带出来的一点点不算。
const CELL: u16 = 10;
/// 挨着的至少这么多格变了才算一块；再少的不管。
const GROUP: usize = 3;
/// 隔着不到这么多格的算挨着：缩小以后，一个字的笔画会断开。
const REACH: usize = 2;
/// 鼠标最多多大（格）：1280 宽的画面，一格是 2 个像素。
const POINTER: usize = 14;
/// 鼠标在两处的大小最多差几格：挪的不是整格，缩出来会差一点。
const SLACK: usize = 2;
/// 两处的样子要多像才算同一个鼠标，百分之几。宁可认不出鼠标：两处同时各改了一个字也可能很像，编的几百对里，到这么像的不到
/// 百分之一；鼠标挪了地方的认得出一半多。
const ALIKE: i64 = 90;

/// 缩小的灰度图。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumb {
    width: usize,
    cells: Vec<u8>,
}

/// 变了的一块：四边（都算在里面）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Patch {
    left: usize,
    right: usize,
    top: usize,
    bottom: usize,
    cells: usize,
}

impl Patch {
    fn width(self) -> usize {
        self.right - self.left + 1
    }

    fn height(self) -> usize {
        self.bottom - self.top + 1
    }
}

impl Thumb {
    /// 从 JPEG 读，每 2×2 个像素平均成一格；读不懂的是 `None`。
    #[must_use]
    pub fn from_jpeg(bytes: &[u8]) -> Option<Thumb> {
        let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::Luma);
        let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
        let pixels = decoder.decode().ok()?;
        let (wide, high) = decoder.dimensions()?;
        let (width, height) = (wide / 2, high / 2);
        if width == 0 || pixels.len() != wide * high {
            return None;
        }
        let at = |x: usize, y: usize| u16::from(pixels[y * wide + x]);
        let cells = (0..height)
            .flat_map(|y| (0..width).map(move |x| (2 * x, 2 * y)))
            .map(|(x, y)| {
                let sum = at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1);
                u8::try_from(sum / 4).unwrap_or(u8::MAX)
            })
            .collect();
        Some(Thumb { width, cells })
    }

    /// 从这一张到 `now`，画面算没变：没有哪一块变了，或者只是鼠标挪了地方。大小不一样的算变了。
    #[must_use]
    pub fn still(&self, now: &Thumb) -> bool {
        if self.width != now.width || self.cells.len() != now.cells.len() {
            return false;
        }
        let change: Vec<i16> = self
            .cells
            .iter()
            .zip(&now.cells)
            .map(|(before, now)| i16::from(*now) - i16::from(*before))
            .collect();
        match patches(&change, self.width)[..] {
            [] => true,
            [one, two] => moved(&change, self.width, one, two),
            _ => false,
        }
    }
}

/// 变了的几块，最多找三块（再多的不用数，反正是变了）。
fn patches(change: &[i16], width: usize) -> Vec<Patch> {
    let mut left: Vec<bool> = change
        .iter()
        .map(|change| change.unsigned_abs() >= CELL)
        .collect();
    let height = change.len() / width;
    let mut out = Vec::new();
    let mut todo = Vec::new();
    for start in 0..left.len() {
        if !std::mem::take(&mut left[start]) {
            continue;
        }
        let (x, y) = (start % width, start / width);
        let mut patch = Patch {
            left: x,
            right: x,
            top: y,
            bottom: y,
            cells: 0,
        };
        todo.push((x, y));
        while let Some((x, y)) = todo.pop() {
            patch.cells += 1;
            patch.left = patch.left.min(x);
            patch.right = patch.right.max(x);
            patch.top = patch.top.min(y);
            patch.bottom = patch.bottom.max(y);
            for near_y in y.saturating_sub(REACH)..(y + REACH + 1).min(height) {
                for near_x in x.saturating_sub(REACH)..(x + REACH + 1).min(width) {
                    if std::mem::take(&mut left[near_y * width + near_x]) {
                        todo.push((near_x, near_y));
                    }
                }
            }
        }
        if patch.cells >= GROUP {
            out.push(patch);
        }
        if out.len() > 2 {
            break;
        }
    }
    out
}

/// 两块是不是同一个鼠标挪了地方：都很小，差不多大，一块里的变化反过来和另一块里的很像。底色差得多的认不出来，当变了。
fn moved(change: &[i16], width: usize, one: Patch, two: Patch) -> bool {
    let small = |patch: Patch| patch.width() <= POINTER && patch.height() <= POINTER;
    if !small(one)
        || !small(two)
        || one.width().abs_diff(two.width()) > SLACK
        || one.height().abs_diff(two.height()) > SLACK
    {
        return false;
    }
    let at = |x: Option<usize>, y: Option<usize>| -> i64 {
        x.zip(y)
            .filter(|(x, _)| *x < width)
            .and_then(|(x, y)| change.get(y * width + x))
            .map_or(0, |change| i64::from(*change))
    };
    let (wide, high) = (one.width().max(two.width()), one.height().max(two.height()));
    // 对齐差几格都试一遍，取最像的。
    let shifts = 0..=2 * SLACK;
    shifts
        .clone()
        .flat_map(|down| shifts.clone().map(move |right| (right, down)))
        .any(|(right, down)| {
            let (mut both, mut first, mut second) = (0, 0, 0);
            for y in 0..high + SLACK {
                for x in 0..wide + SLACK {
                    let gone = at(Some(one.left + x), Some(one.top + y));
                    let came = at(
                        (two.left + x + right).checked_sub(SLACK),
                        (two.top + y + down).checked_sub(SLACK),
                    );
                    both -= gone * came;
                    first += gone * gone;
                    second += came * came;
                }
            }
            // 余弦相似度到了 ALIKE%，两边平方，不开方。
            both > 0 && both * both * 10_000 >= first * second * ALIKE * ALIKE
        })
}

#[cfg(test)]
mod tests;
