//! 把一段文字画成二维码的 PNG：黑白、四格留白、整张图大约 400 多像素，手机好扫。

use qrcodegen::{QrCode, QrCodeEcc};

/// 留白多少格（二维码的规范要求至少 4 格）。
const QUIET: usize = 4;
/// 图的边长大约多少像素。
const TARGET_PX: usize = 480;

/// 画二维码。
///
/// # Errors
/// 文字太长编不成二维码，或者 PNG 编码出错。
pub fn qr_png(text: &str) -> Result<Vec<u8>, String> {
    let code = QrCode::encode_text(text, QrCodeEcc::Medium).map_err(|e| e.to_string())?;
    let size = usize::try_from(code.size()).map_err(|e| e.to_string())?;
    let modules = size + QUIET * 2;
    let scale = (TARGET_PX / modules).max(4);
    let px = modules * scale;
    let mut pixels = vec![255u8; px * px];
    for y in 0..px {
        let my = (y / scale).checked_sub(QUIET);
        for x in 0..px {
            let mx = (x / scale).checked_sub(QUIET);
            if let (Some(mx), Some(my)) = (mx, my)
                && mx < size
                && my < size
                && dark(&code, mx, my)
            {
                pixels[y * px + x] = 0;
            }
        }
    }
    let px32 = u32::try_from(px).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, px32, px32);
    enc.set_color(png::ColorType::Grayscale);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(&pixels).map_err(|e| e.to_string())?;
    w.finish().map_err(|e| e.to_string())?;
    Ok(out)
}

/// 二维码的格子（不带留白）：`[行][列]`，`true` 是深色。终端里画字符画用（施工 LV-10 加的）。
///
/// # Errors
/// 文字太长编不成二维码。
pub fn qr_modules(text: &str) -> Result<Vec<Vec<bool>>, String> {
    let code = QrCode::encode_text(text, QrCodeEcc::Medium).map_err(|e| e.to_string())?;
    let size = usize::try_from(code.size()).map_err(|e| e.to_string())?;
    Ok((0..size)
        .map(|y| (0..size).map(|x| dark(&code, x, y)).collect())
        .collect())
}

fn dark(code: &QrCode, x: usize, y: usize) -> bool {
    match (i32::try_from(x), i32::try_from(y)) {
        (Ok(x), Ok(y)) => code.get_module(x, y),
        _ => false,
    }
}

/// 图的边长（像素）和每格几个像素，测试用。
#[cfg(test)]
pub(crate) fn layout(text: &str) -> Option<(usize, usize, usize)> {
    let code = QrCode::encode_text(text, QrCodeEcc::Medium).ok()?;
    let size = usize::try_from(code.size()).ok()?;
    let modules = size + QUIET * 2;
    let scale = (TARGET_PX / modules).max(4);
    Some((size, scale, modules * scale))
}
