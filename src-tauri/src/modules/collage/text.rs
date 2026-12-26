use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use image::{Rgb, RgbImage};
use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

/// 缓存加载后的系统字体原始字节，避免每次拼图重复读盘。
pub struct LoadedFont {
    bytes: Vec<u8>,
}

impl LoadedFont {
    pub fn as_ref(&self) -> Option<FontRef<'_>> {
        FontRef::try_from_slice_and_index(&self.bytes, 0)
            .or_else(|_| FontRef::try_from_slice(&self.bytes))
            .ok()
    }
}

static REGULAR_FONT: OnceLock<Option<LoadedFont>> = OnceLock::new();
static BOLD_FONT: OnceLock<Option<LoadedFont>> = OnceLock::new();

pub fn get_system_font(bold: bool) -> Option<&'static LoadedFont> {
    if bold {
        BOLD_FONT.get_or_init(|| load_first_available(true)).as_ref()
    } else {
        REGULAR_FONT
            .get_or_init(|| load_first_available(false))
            .as_ref()
    }
}

fn load_first_available(bold: bool) -> Option<LoadedFont> {
    let candidates = font_candidates(bold);
    for path in candidates {
        if !path.is_file() {
            continue;
        }
        if let Ok(bytes) = fs::read(&path) {
            if FontRef::try_from_slice_and_index(&bytes, 0)
                .or_else(|_| FontRef::try_from_slice(&bytes))
                .is_ok()
            {
                return Some(LoadedFont { bytes });
            }
        }
    }
    None
}

fn font_candidates(bold: bool) -> Vec<PathBuf> {
    let mut paths = Vec::new();

    #[cfg(target_os = "windows")]
    {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
        let fonts = PathBuf::from(windir).join("Fonts");
        let names: &[&str] = if bold {
            &[
                "msyhbd.ttc",
                "msyh.ttc",
                "segoeuib.ttf",
                "arialbd.ttf",
                "arial.ttf",
            ]
        } else {
            &["msyh.ttc", "segoeui.ttf", "arial.ttf"]
        };
        for n in names {
            paths.push(fonts.join(n));
        }
    }

    #[cfg(target_os = "macos")]
    {
        let names: &[&str] = if bold {
            &[
                "/System/Library/Fonts/PingFang.ttc",
                "/System/Library/Fonts/Hiragino Sans GB.ttc",
                "/System/Library/Fonts/Helvetica.ttc",
            ]
        } else {
            &[
                "/System/Library/Fonts/PingFang.ttc",
                "/System/Library/Fonts/Hiragino Sans GB.ttc",
                "/System/Library/Fonts/Helvetica.ttc",
            ]
        };
        for n in names {
            paths.push(PathBuf::from(n));
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let names = [
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ];
        for n in names {
            paths.push(PathBuf::from(n));
        }
    }

    paths
}

pub fn measure_text_width(font: &FontRef<'_>, text: &str, px_size: f32) -> f32 {
    let scaled = font.as_scaled(PxScale::from(px_size));
    let mut width = 0.0_f32;
    let mut prev = None;
    for ch in text.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            width += scaled.kern(p, gid);
        }
        width += scaled.h_advance(gid);
        prev = Some(gid);
    }
    width
}

/// 超长文本按像素宽度截断并加省略号。
pub fn fit_text(font: Option<&FontRef<'_>>, text: &str, px_size: f32, max_width: f32) -> String {
    let Some(f) = font else {
        return text.to_string();
    };
    if max_width <= 0.0 || measure_text_width(f, text, px_size) <= max_width {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut low = 0usize;
    let mut high = chars.len();
    while low < high {
        let mid = (low + high).div_ceil(2);
        let candidate: String = chars[..mid].iter().collect::<String>() + "…";
        if measure_text_width(f, &candidate, px_size) <= max_width {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    chars[..low].iter().collect::<String>() + "…"
}

/// 在图像指定左上角 (x, y) 绘制抗锯齿文本。
pub fn draw_text(
    img: &mut RgbImage,
    font: Option<&FontRef<'_>>,
    text: &str,
    x: i32,
    y: i32,
    px_size: f32,
    color: [u8; 3],
) {
    let Some(f) = font else { return };
    let scaled = f.as_scaled(PxScale::from(px_size));
    let baseline_y = y as f32 + scaled.ascent();
    let mut cursor_x = x as f32;
    let mut prev = None;
    let img_w = img.width() as i32;
    let img_h = img.height() as i32;

    for ch in text.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            cursor_x += scaled.kern(p, gid);
        }
        let glyph = gid.with_scale_and_position(PxScale::from(px_size), ab_glyph::point(cursor_x, baseline_y));
        if let Some(outlined) = f.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            let min_x = bounds.min.x.floor() as i32;
            let min_y = bounds.min.y.floor() as i32;
            outlined.draw(|gx, gy, cov| {
                let alpha = cov.clamp(0.0, 1.0);
                if alpha <= 0.01 {
                    return;
                }
                let px = min_x + gx as i32;
                let py = min_y + gy as i32;
                if px < 0 || py < 0 || px >= img_w || py >= img_h {
                    return;
                }
                let dst = img.get_pixel_mut(px as u32, py as u32);
                let inv = 1.0 - alpha;
                dst[0] = (color[0] as f32 * alpha + dst[0] as f32 * inv).round() as u8;
                dst[1] = (color[1] as f32 * alpha + dst[1] as f32 * inv).round() as u8;
                dst[2] = (color[2] as f32 * alpha + dst[2] as f32 * inv).round() as u8;
            });
        }
        cursor_x += scaled.h_advance(gid);
        prev = Some(gid);
    }
}

/// 在矩形框 (x0, y0, x1, y1) 内居中绘制文本。
pub fn draw_centered(
    img: &mut RgbImage,
    font: Option<&FontRef<'_>>,
    text: &str,
    box_rect: (i32, i32, i32, i32),
    px_size: f32,
    color: [u8; 3],
) {
    let Some(f) = font else { return };
    let (x0, y0, x1, y1) = box_rect;
    let w = measure_text_width(f, text, px_size);
    let scaled = f.as_scaled(PxScale::from(px_size));
    let h = scaled.ascent() - scaled.descent();
    let tx = x0 + ((x1 - x0) as f32 - w) as i32 / 2;
    let ty = y0 + ((y1 - y0) as f32 - h) as i32 / 2;
    draw_text(img, Some(f), text, tx, ty, px_size, color);
}

pub fn fill_rect(img: &mut RgbImage, x0: u32, y0: u32, x1: u32, y1: u32, color: [u8; 3]) {
    let max_x = x1.min(img.width());
    let max_y = y1.min(img.height());
    let px = Rgb(color);
    for y in y0..max_y {
        for x in x0..max_x {
            img.put_pixel(x, y, px);
        }
    }
}

pub fn stroke_rect(img: &mut RgbImage, x: u32, y: u32, w: u32, h: u32, color: [u8; 3]) {
    if w == 0 || h == 0 {
        return;
    }
    let px = Rgb(color);
    let x1 = (x + w - 1).min(img.width().saturating_sub(1));
    let y1 = (y + h - 1).min(img.height().saturating_sub(1));
    for cx in x..=x1 {
        if y < img.height() {
            img.put_pixel(cx, y, px);
        }
        if y1 < img.height() {
            img.put_pixel(cx, y1, px);
        }
    }
    for cy in y..=y1 {
        if x < img.width() {
            img.put_pixel(x, cy, px);
        }
        if x1 < img.width() {
            img.put_pixel(x1, cy, px);
        }
    }
}
