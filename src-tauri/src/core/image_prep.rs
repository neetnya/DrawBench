use crate::modules::metadata::exif::read_image_orientation;
use fast_image_resize::images::Image;
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::codecs::png::PngEncoder;
use image::{ColorType, DynamicImage, ImageEncoder, ImageReader, RgbaImage};
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageInputInfo {
    pub width: u32,
    pub height: u32,
    pub orientation: u16,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageInputPlan {
    pub width: u32,
    pub height: u32,
    pub padded_width: u32,
    pub padded_height: u32,
    pub needs_crop: bool,
}

pub struct PreparedImageInput {
    pub plan: ImageInputPlan,
    pub png_bytes: Vec<u8>,
}

/// 按 EXIF Orientation (1..=8) 对已解码图像应用方向校正。
pub fn apply_exif_orientation(img: DynamicImage, orientation: u16) -> DynamicImage {
    match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

/// 解码任意支持格式的图片并应用 EXIF 方向校正。
pub fn decode_oriented_image(path: &Path) -> Result<DynamicImage, String> {
    let orientation = read_image_orientation(path).unwrap_or(1);
    let img = ImageReader::open(path)
        .map_err(|e| format!("打开图片失败（{}）：{e}", path.display()))?
        .with_guessed_format()
        .map_err(|e| format!("识别图片格式失败（{}）：{e}", path.display()))?
        .decode()
        .map_err(|e| format!("解码图片失败（{}）：{e}", path.display()))?;
    Ok(apply_exif_orientation(img, orientation))
}

pub fn read_info(path: &Path) -> Result<ImageInputInfo, String> {
    let orientation = read_image_orientation(path).unwrap_or(1);
    let (raw_w, raw_h) = ImageReader::open(path)
        .map_err(|e| format!("打开图片失败：{e}"))?
        .with_guessed_format()
        .map_err(|e| format!("识别图片格式失败：{e}"))?
        .into_dimensions()
        .map_err(|e| format!("读取图片尺寸失败：{e}"))?;

    let (width, height) = if (5..=8).contains(&orientation) {
        (raw_h, raw_w)
    } else {
        (raw_w, raw_h)
    };

    Ok(ImageInputInfo {
        width,
        height,
        orientation,
    })
}

const MAX_OUTPUT_PIXELS: u64 = 64_000_000;
const MAX_OUTPUT_EDGE: u32 = 16_384;

pub fn plan_resize(
    info: &ImageInputInfo,
    max_pixels: u64,
    max_long_edge: u32,
    alignment: u32,
) -> Result<ImageInputPlan, String> {
    if info.width == 0 || info.height == 0 {
        return Err("图片尺寸无效".into());
    }
    let alignment = alignment.clamp(1, 256);
    let max_pixels = max_pixels.clamp(65536, MAX_OUTPUT_PIXELS);
    let max_long_edge = max_long_edge.clamp(64, MAX_OUTPUT_EDGE);

    let pixels = info.width as u64 * info.height as u64;
    let long_edge = info.width.max(info.height);
    let scale = 1.0_f64
        .min((max_pixels as f64 / pixels as f64).sqrt())
        .min(max_long_edge as f64 / long_edge as f64);

    let mut width = ((info.width as f64 * scale).floor() as u32).max(1);
    let mut height = ((info.height as f64 * scale).floor() as u32).max(1);
    let max_w = (max_pixels / height as u64).clamp(1, u32::MAX as u64) as u32;
    width = width.min(max_w).max(1);
    let max_h = (max_pixels / width as u64).clamp(1, u32::MAX as u64) as u32;
    height = height.min(max_h).max(1);

    let align = |v: u32| -> Result<u32, String> {
        v.div_ceil(alignment)
            .checked_mul(alignment)
            .ok_or_else(|| "对齐后的目标尺寸溢出".to_string())
    };
    let padded_width = align(width)?;
    let padded_height = align(height)?;
    if (padded_width as u64).saturating_mul(padded_height as u64) > MAX_OUTPUT_PIXELS * 2 {
        return Err(format!(
            "对齐后的参考图尺寸过大（{padded_width}×{padded_height}）"
        ));
    }
    let needs_crop = width != padded_width || height != padded_height;

    Ok(ImageInputPlan {
        width,
        height,
        padded_width,
        padded_height,
        needs_crop,
    })
}

/// 图生图预处理：EXIF 校正 -> Lanczos3 缩放 -> 边缘像素复制补齐到 alignment 倍数 -> 编码 PNG。
pub fn prepare_img2img(
    path: &Path,
    max_pixels: u64,
    max_long_edge: u32,
    alignment: u32,
) -> Result<PreparedImageInput, String> {
    let img = decode_oriented_image(path)?;
    let info = ImageInputInfo {
        width: img.width(),
        height: img.height(),
        orientation: 1,
    };
    let plan = plan_resize(&info, max_pixels, max_long_edge, alignment)?;

    let rgba: RgbaImage = img.to_rgba8();
    let scaled_bytes = if rgba.width() == plan.width && rgba.height() == plan.height {
        rgba.into_raw()
    } else {
        let src = Image::from_vec_u8(rgba.width(), rgba.height(), rgba.into_raw(), PixelType::U8x4)
            .map_err(|e| format!("创建源图缓冲失败：{e}"))?;
        let mut dst = Image::new(plan.width, plan.height, PixelType::U8x4);
        let mut resizer = Resizer::new();
        let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3));
        resizer
            .resize(&src, &mut dst, Some(&options))
            .map_err(|e| format!("图生图缩放失败：{e}"))?;
        dst.into_vec()
    };

    let pw = plan.padded_width as usize;
    let ph = plan.padded_height as usize;
    let w = plan.width as usize;
    let h = plan.height as usize;
    let mut padded = vec![0u8; pw * ph * 4];

    for y in 0..h {
        let src_row = &scaled_bytes[y * w * 4..(y + 1) * w * 4];
        let dst_row_start = y * pw * 4;
        padded[dst_row_start..dst_row_start + w * 4].copy_from_slice(src_row);
        // 右侧边缘像素复制补边
        if pw > w {
            let last_px = &src_row[(w - 1) * 4..w * 4];
            for x in w..pw {
                let off = dst_row_start + x * 4;
                padded[off..off + 4].copy_from_slice(last_px);
            }
        }
    }
    // 底部边缘行复制补边
    if ph > h {
        let last_row_start = (h - 1) * pw * 4;
        let last_row = padded[last_row_start..last_row_start + pw * 4].to_vec();
        for y in h..ph {
            let off = y * pw * 4;
            padded[off..off + pw * 4].copy_from_slice(&last_row);
        }
    }

    let mut png_bytes = Vec::new();
    PngEncoder::new(&mut png_bytes)
        .write_image(&padded, plan.padded_width, plan.padded_height, ColorType::Rgba8.into())
        .map_err(|e| format!("编码 PNG 失败：{e}"))?;

    Ok(PreparedImageInput { plan, png_bytes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_resize_handles_extreme_max_pixels_without_div_zero_or_overflow() {
        let info = ImageInputInfo {
            width: 1000,
            height: 1,
            orientation: 1,
        };
        // 曾经在 max_pixels = 2^32 且 height = 1 时因 u64->u32 截断为 0 导致除零 panic
        let plan = plan_resize(&info, 4_294_967_296, u32::MAX, 64).unwrap();
        assert_eq!(plan.width, 1000);
        assert_eq!(plan.height, 1);
        assert_eq!(plan.padded_width, 1024);
        assert_eq!(plan.padded_height, 64);
        assert!(plan.needs_crop);
    }
}
