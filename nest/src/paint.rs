// Paint rectangles and text into a 0x00RRGGBB pixel buffer.

use crate::css::Color;
use crate::layout::Fonts;

pub fn fill(
    buffer: &mut [u32],
    width: usize,
    height: usize,
    rect: (i32, i32, i32, i32),
    color: Color,
) {
    let (x, y, w, h) = rect;
    let left = x.max(0) as usize;
    let top = y.max(0) as usize;
    let right = (x + w).min(width as i32).max(0) as usize;
    let bottom = (y + h).min(height as i32).max(0) as usize;
    if left >= right || top >= bottom {
        return;
    }

    let pixel = pack(color);
    for row in top..bottom {
        let start = row * width + left;
        let end = row * width + right;
        buffer[start..end].fill(pixel);
    }
}

pub fn text(
    buffer: &mut [u32],
    width: usize,
    height: usize,
    x: i32,
    baseline: i32,
    content: &str,
    size: f32,
    bold: bool,
    color: Color,
    underline: bool,
    fonts: &Fonts,
) {
    let font = fonts.font(bold);
    let mut pen = x;

    for ch in content.chars() {
        let (metrics, bitmap) = font.rasterize(ch, size);
        if metrics.width > 0 && metrics.height > 0 {
            let glyph_x = pen + metrics.xmin;
            let glyph_y = baseline - (metrics.height as i32 + metrics.ymin);
            for row in 0..metrics.height {
                let target_y = glyph_y + row as i32;
                if target_y < 0 || target_y >= height as i32 {
                    continue;
                }
                for column in 0..metrics.width {
                    let target_x = glyph_x + column as i32;
                    if target_x < 0 || target_x >= width as i32 {
                        continue;
                    }
                    let coverage = bitmap[row * metrics.width + column] as u32;
                    if coverage == 0 {
                        continue;
                    }
                    let index = target_y as usize * width + target_x as usize;
                    buffer[index] = blend(buffer[index], color, coverage);
                }
            }
        }
        pen += metrics.advance_width.round() as i32;
    }

    if underline {
        let text_width = fonts.measure(content, size, bold).round() as i32;
        fill(
            buffer,
            width,
            height,
            (x, baseline + 2, text_width, 1),
            color,
        );
    }
}

fn pack(color: Color) -> u32 {
    ((color.r as u32) << 16) | ((color.g as u32) << 8) | color.b as u32
}

fn blend(destination: u32, color: Color, coverage: u32) -> u32 {
    let alpha = coverage.min(255);
    let inverse = 255 - alpha;
    let dr = (destination >> 16) & 0xff;
    let dg = (destination >> 8) & 0xff;
    let db = destination & 0xff;
    let r = (color.r as u32 * alpha + dr * inverse) / 255;
    let g = (color.g as u32 * alpha + dg * inverse) / 255;
    let b = (color.b as u32 * alpha + db * inverse) / 255;
    (r << 16) | (g << 8) | b
}
