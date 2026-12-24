//! 比画面有没有变：OBS 缩到很小的一张 PNG 换成灰度，一格一格比。

/// 一格差到这么多（0 到 255）算变了：JPEG、缩小带来的一点点不算。没有量过。
const CELL: u8 = 12;
/// 变了的格子不到千分之几，算几乎没变：鼠标、时钟这些。没有量过。
const FEW: usize = 5;

/// 很小的灰度图。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumb {
    width: u32,
    cells: Vec<u8>,
}

impl Thumb {
    /// 从 PNG 读；读不懂的是 `None`。
    #[must_use]
    pub fn from_png(bytes: &[u8]) -> Option<Thumb> {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().ok()?;
        let mut pixels = vec![0; reader.output_buffer_size()?];
        let info = reader.next_frame(&mut pixels).ok()?;
        pixels.truncate(info.buffer_size());
        let samples = info.color_type.samples();
        let cells = pixels
            .chunks_exact(samples)
            .map(|pixel| match pixel {
                [red, green, blue, ..] => {
                    let sum =
                        u32::from(*red) * 299 + u32::from(*green) * 587 + u32::from(*blue) * 114;
                    u8::try_from(sum / 1_000).unwrap_or(u8::MAX)
                }
                _ => pixel[0],
            })
            .collect();
        Some(Thumb {
            width: info.width,
            cells,
        })
    }

    /// 和 `other` 几乎一样：一样大，变了的格子很少。
    #[must_use]
    pub fn near(&self, other: &Thumb) -> bool {
        let changed = self
            .cells
            .iter()
            .zip(&other.cells)
            .filter(|(one, two)| one.abs_diff(**two) >= CELL)
            .count();
        self.width == other.width
            && self.cells.len() == other.cells.len()
            && changed * 1_000 < self.cells.len() * FEW
    }
}
