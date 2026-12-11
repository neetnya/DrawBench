use crate::core::image_prep::decode_oriented_image;
use fast_image_resize::images::Image;
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::DynamicImage;
use std::cell::RefCell;
use std::path::Path;

thread_local! {
    static WD14_RESIZER: RefCell<Resizer> = RefCell::new(Resizer::new());
}

/// 图片解码 + 预处理：完全对齐 SmilingWolf WD 系列模型的输入约定：
/// decode(带 EXIF 方向) -> 白底 Alpha 混合 -> 等比 Lanczos3 缩放 -> 白底居中补边 -> BGR float32 (NHWC, 0~255)
pub fn prepare_wd14_input(path: &Path, size: usize) -> Result<(Vec<f32>, u32, u32), String> {
    let img = decode_oriented_image(path)?;
    let src_w = img.width();
    let src_h = img.height();
    if src_w == 0 || src_h == 0 {
        return Err("图片尺寸无效".into());
    }

    // 已经是不透明 RGB8 时直通跳过 RGBA 转换；带透明通道时按白底做 Alpha 混合
    let rgb_raw = match img {
        DynamicImage::ImageRgb8(rgb) => rgb.into_raw(),
        other => {
            let rgba = other.to_rgba8();
            let mut buf = Vec::with_capacity((src_w as usize) * (src_h as usize) * 3);
            for px in rgba.pixels() {
                let a = px[3] as u32;
                if a == 255 {
                    buf.push(px[0]);
                    buf.push(px[1]);
                    buf.push(px[2]);
                } else {
                    let inv = 255 - a;
                    buf.push(((px[0] as u32 * a + 255 * inv + 127) / 255) as u8);
                    buf.push(((px[1] as u32 * a + 255 * inv + 127) / 255) as u8);
                    buf.push(((px[2] as u32 * a + 255 * inv + 127) / 255) as u8);
                }
            }
            buf
        }
    };

    let ratio = size as f64 / (src_w.max(src_h) as f64);
    let new_w = ((src_w as f64 * ratio).round() as usize).clamp(1, size) as u32;
    let new_h = ((src_h as f64 * ratio).round() as usize).clamp(1, size) as u32;

    let resized_rgb = if new_w == src_w && new_h == src_h {
        rgb_raw
    } else {
        let src_view = Image::from_vec_u8(src_w, src_h, rgb_raw, PixelType::U8x3)
            .map_err(|e| format!("构造源图失败：{e}"))?;
        let mut dst_view = Image::new(new_w, new_h, PixelType::U8x3);
        let opts = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3));
        WD14_RESIZER.with(|cell| {
            cell.borrow_mut()
                .resize(&src_view, &mut dst_view, Some(&opts))
                .map_err(|e| format!("Lanczos3 缩放失败：{e}"))
        })?;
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
        let src_row = y * nw * 3;
        let dst_row = (dst_y * size + offset_x) * 3;
        for x in 0..nw {
            let s = src_row + x * 3;
            let d = dst_row + x * 3;
            tensor[d] = resized_rgb[s + 2] as f32;
            tensor[d + 1] = resized_rgb[s + 1] as f32;
            tensor[d + 2] = resized_rgb[s] as f32;
        }
    }

    Ok((tensor, src_w, src_h))
}
