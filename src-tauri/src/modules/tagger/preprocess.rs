use crate::core::image_prep::decode_oriented_image;
use fast_image_resize::images::Image;
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use std::path::Path;

/// 图片解码 + 预处理：完全对齐 SmilingWolf WD 系列模型的输入约定：
/// decode(带 EXIF 方向) -> 白底 Alpha 混合 -> 等比 Lanczos3 缩放 -> 白底居中补边 -> BGR float32 (NHWC, 0~255)
pub fn prepare_wd14_input(path: &Path, size: usize) -> Result<(Vec<f32>, u32, u32), String> {
    let img = decode_oriented_image(path)?;
    let src_w = img.width();
    let src_h = img.height();
    if src_w == 0 || src_h == 0 {
        return Err("图片尺寸无效".into());
    }

    // 透明底图片按白底做 Alpha 混合，并输出 RGB8 供 SIMD Lanczos3 缩放
    let rgba = img.to_rgba8();
    let mut rgb_raw = Vec::with_capacity((src_w as usize) * (src_h as usize) * 3);
    for px in rgba.pixels() {
        let a = px[3] as u32;
        if a == 255 {
            rgb_raw.push(px[0]);
            rgb_raw.push(px[1]);
            rgb_raw.push(px[2]);
        } else {
            let inv = 255 - a;
            rgb_raw.push(((px[0] as u32 * a + 255 * inv + 127) / 255) as u8);
            rgb_raw.push(((px[1] as u32 * a + 255 * inv + 127) / 255) as u8);
            rgb_raw.push(((px[2] as u32 * a + 255 * inv + 127) / 255) as u8);
        }
    }

    let ratio = size as f64 / (src_w.max(src_h) as f64);
    let new_w = ((src_w as f64 * ratio).round() as usize).clamp(1, size) as u32;
    let new_h = ((src_h as f64 * ratio).round() as usize).clamp(1, size) as u32;

    let resized_rgb = if new_w == src_w && new_h == src_h {
        rgb_raw
    } else {
        let src_view = Image::from_vec_u8(src_w, src_h, rgb_raw, PixelType::U8x3)
            .map_err(|e| format!("构造源图失败：{e}"))?;
        let mut dst_view = Image::new(new_w, new_h, PixelType::U8x3);
        let mut resizer = Resizer::new();
        let opts = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3));
        resizer
            .resize(&src_view, &mut dst_view, Some(&opts))
            .map_err(|e| format!("Lanczos3 缩放失败：{e}"))?;
        dst_view.into_vec()
    };

    // 居中贴到 size×size 白底画布，同时转为 BGR float32 (0..255, NHWC)
    let mut tensor = vec![255.0_f32; size * size * 3];
    let offset_x = (size - new_w as usize) / 2;
    let offset_y = (size - new_h as usize) / 2;
    let nw = new_w as usize;
    let nh = new_h as usize;

    for y in 0..nh {
        let dst_y = offset_y + y;
        for x in 0..nw {
            let src_idx = (y * nw + x) * 3;
            let dst_idx = (dst_y * size + (offset_x + x)) * 3;
            // RGB -> BGR
            tensor[dst_idx] = resized_rgb[src_idx + 2] as f32;
            tensor[dst_idx + 1] = resized_rgb[src_idx + 1] as f32;
            tensor[dst_idx + 2] = resized_rgb[src_idx] as f32;
        }
    }

    Ok((tensor, src_w, src_h))
}
