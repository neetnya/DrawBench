use super::models::{CollageProgress, CollageRunRequest, CollageSummary};
use super::text::{draw_centered, draw_text, fill_rect, fit_text, get_system_font, stroke_rect};
use crate::core::image_prep::decode_oriented_image;
use crate::core::scanner::{matches_ext, natural_cmp, ALL_IMAGE_EXTS};
use fast_image_resize::images::Image;
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPEncoder;
use image::{ColorType, ImageEncoder, Rgb, RgbImage};
use regex::Regex;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use walkdir::WalkDir;

const BACKGROUND: [u8; 3] = [245, 245, 245];
const TILE_BACKGROUND: [u8; 3] = [232, 232, 232];
const BORDER_COLOR: [u8; 3] = [190, 190, 190];
const MISSING_COLOR: [u8; 3] = [220, 220, 220];
const MISSING_TEXT: [u8; 3] = [120, 120, 120];
const ERROR_COLOR: [u8; 3] = [255, 220, 220];
const ERROR_TEXT: [u8; 3] = [180, 0, 0];
const LABEL_TEXT: [u8; 3] = [25, 25, 25];

/// 扫描根目录下所有模型子文件夹（跳过 `.` 和 `_` 开头目录），自然排序。
pub fn scan_model_dirs(base: &Path) -> Vec<String> {
    if !base.is_dir() {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(base) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().to_str().map(|s| s.to_string()))
        .filter(|name| !name.starts_with('.') && !name.starts_with('_'))
        .collect();
    names.sort_by(|a, b| natural_cmp(a, b));
    names
}

pub fn compute_grid_dims(count: usize) -> (usize, usize) {
    if count <= 3 {
        return (count.max(1), 1);
    }
    if count <= 6 {
        return if count == 4 { (2, 2) } else { (3, 2) };
    }
    let s = (count as f64).sqrt().floor() as usize;
    if s * s == count {
        (s, s)
    } else if count <= s * (s + 1) {
        (s, s + 1)
    } else {
        (s + 1, s + 1)
    }
}

/// 纯 Rust 拼图引擎（完整替代原版 gen_sheets_cli.py + Pillow，零 Python 依赖）。
pub fn run_collage_blocking(
    req: &CollageRunRequest,
    cancel: Arc<AtomicBool>,
    emit_log: impl Fn(String),
    emit_progress: impl Fn(CollageProgress),
) -> Result<CollageSummary, String> {
    let base = PathBuf::from(req.base_dir.trim());
    if !base.is_dir() {
        return Err(format!("目录不存在或不是有效目录：{}", base.display()));
    }

    let tile = req.tile.clamp(64, 4096);
    let gap = req.gap.clamp(0, 200);
    let rows_per_sheet = req.rows.min(500);
    let quality = req.quality.clamp(1, 100);
    let fit_cover = req.fit.eq_ignore_ascii_case("cover");
    let fmt = match req.format.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "jpg",
        "webp" => "webp",
        _ => "png",
    };
    let match_stem = req.match_mode.eq_ignore_ascii_case("stem");

    let clean_prefix: String = req
        .prefix
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '_' | '-' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut prefix = if clean_prefix.is_empty() {
        "sheet".to_string()
    } else {
        clean_prefix
    };

    let output_dir = resolve_output_dir(&base, &req.out_dir);

    let mut flat_images: Vec<PathBuf> = Vec::new();
    let mut models: Vec<(String, PathBuf)> = Vec::new();
    let mut entries: HashMap<String, HashMap<String, PathBuf>> = HashMap::new();
    let mut keys: Vec<String> = Vec::new();

    if req.flat {
        if canonical_or_raw(&output_dir) == canonical_or_raw(&base) {
            return Err("平铺模式需要独立的输出目录，请更改输出目录。".into());
        }
        flat_images = collect_flat_images(&base, &output_dir);
        if flat_images.is_empty() {
            return Err("所选目录及其子目录中没有找到支持的图片文件。".into());
        }
        prefix = format!("flat_{prefix}");
        let base_name = base
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("images")
            .to_string();
        keys.push(base_name);
        emit_log(format!("[INFO] 平铺模式识别到 {} 张图片。", flat_images.len()));
    } else {
        if !req.selected_models.is_empty() {
            let mut seen = HashSet::new();
            for name in &req.selected_models {
                if !seen.insert(name.clone()) {
                    continue;
                }
                let mut comps = Path::new(name).components();
                let is_single_normal = matches!(
                    (comps.next(), comps.next()),
                    (Some(Component::Normal(_)), None)
                );
                if !is_single_normal {
                    emit_log(format!("[WARN] 非法模型子目录名，已跳过：{name}"));
                    continue;
                }
                let cand = base.join(name);
                if cand.is_dir() {
                    models.push((name.clone(), cand));
                } else {
                    emit_log(format!("[WARN] 模型目录不存在，已跳过：{name}"));
                }
            }
            if models.is_empty() {
                return Err("指定的模型目录全部不存在。".into());
            }
        } else {
            for name in scan_model_dirs(&base) {
                let p = base.join(&name);
                models.push((name, p));
            }
            if models.is_empty() {
                return Err("根目录下没有找到模型文件夹。".into());
            }
        }

        let model_names: Vec<&str> = models.iter().map(|(n, _)| n.as_str()).collect();
        emit_log(format!(
            "[INFO] 识别到 {} 个模型：{}",
            models.len(),
            model_names.join(", ")
        ));

        entries = build_index(&models, match_stem, &emit_log);
        keys = entries.keys().cloned().collect();
        keys.sort_by(|a, b| natural_cmp(a, b));
        if keys.is_empty() {
            return Err("模型文件夹中没有找到支持的图片文件。".into());
        }

        if req.only_common {
            let before = keys.len();
            keys.retain(|k| entries.get(k).map(|m| m.len()).unwrap_or(0) == models.len());
            let skipped = before - keys.len();
            if skipped > 0 {
                emit_log(format!(
                    "[INFO] 已过滤掉 {skipped} 个并非所有模型都存在的文件名。"
                ));
            }
            if keys.is_empty() {
                return Err("没有任何文件名同时存在于所有模型文件夹中。".into());
            }
        }

        if !req.keep_single && models.len() > 1 {
            let before = keys.len();
            keys.retain(|k| entries.get(k).map(|m| m.len()).unwrap_or(0) > 1);
            let skipped = before - keys.len();
            if skipped > 0 {
                emit_log(format!(
                    "[INFO] 已跳过 {skipped} 个没有可对比对象的图片（仅存在于单个模型）。"
                ));
            }
            if keys.is_empty() {
                return Err("没有任何图片同时存在于两个及以上模型，无法生成对比图。".into());
            }
        }

        let total_cells = keys.len() * models.len();
        let present_cells: usize = keys
            .iter()
            .map(|k| entries.get(k).map(|m| m.len()).unwrap_or(0))
            .sum();
        emit_log(format!(
            "[INFO] 共识别到 {} 个不同图片文件名，预计 {total_cells} 个格子（缺失 {} 个）。",
            keys.len(),
            total_cells.saturating_sub(present_cells)
        ));
    }

    if !req.dry_run {
        fs::create_dir_all(&output_dir)
            .map_err(|e| format!("无法创建输出目录（{}）：{e}", output_dir.display()))?;
        emit_log(format!("[INFO] 输出目录：{}", output_dir.display()));
    }

    let title_size = ((tile as f32 * 0.045).round() as u32).max(11);
    let label_size = ((tile as f32 * 0.032).round() as u32).max(10);
    let title_font_holder = get_system_font(true);
    let label_font_holder = get_system_font(false);
    let title_font_owned = title_font_holder.and_then(|f| f.as_ref());
    let label_font_owned = label_font_holder.and_then(|f| f.as_ref());
    let title_font = title_font_owned.as_ref();
    let label_font = label_font_owned.as_ref();

    let mut header_height = if req.show_header { title_size + 14 } else { 0 };
    let mut label_height = if req.show_labels { label_size + 10 } else { 0 };

    let cell_count = if req.flat { flat_images.len() } else { models.len() };
    let grid_mode = req.flat || models.len() > 3;
    let (grid_cols, grid_rows) = compute_grid_dims(cell_count);

    if req.flat {
        header_height = label_height;
        label_height = 0;
    }

    let groups: Vec<Vec<String>> = if grid_mode {
        keys.iter().map(|k| vec![k.clone()]).collect()
    } else if rows_per_sheet == 0 {
        emit_log(format!(
            "[INFO] 行数设为 0，全部 {} 行将放在同一张长图中。",
            keys.len()
        ));
        vec![keys.clone()]
    } else {
        keys.chunks(rows_per_sheet).map(|c| c.to_vec()).collect()
    };

    let width_u64: u64 = if grid_mode {
        (gap as u64)
            .saturating_mul(grid_cols as u64 + 1)
            .saturating_add((grid_cols as u64).saturating_mul(tile as u64))
    } else {
        (gap as u64)
            .saturating_mul(models.len() as u64 + 1)
            .saturating_add((models.len() as u64).saturating_mul(tile as u64))
    };

    let max_height_u64: u64 = if grid_mode {
        let cell_h = header_height as u64 + tile as u64;
        let top_offset = gap as u64 + if req.show_labels && !req.flat { label_height as u64 } else { 0 };
        top_offset.saturating_add((grid_rows as u64).saturating_mul(cell_h + gap as u64))
    } else {
        groups
            .iter()
            .map(|g| {
                (header_height as u64)
                    .saturating_add((g.len() as u64).saturating_mul(label_height as u64 + tile as u64 + gap as u64))
                    .saturating_add(gap as u64)
            })
            .max()
            .unwrap_or(tile as u64)
    };

    const MAX_CANVAS_PIXELS: u64 = 450_000_000;
    if !req.dry_run
        && (width_u64 > u32::MAX as u64
            || max_height_u64 > u32::MAX as u64
            || width_u64.saturating_mul(max_height_u64) > MAX_CANVAS_PIXELS)
    {
        return Err(format!(
            "单张拼图尺寸过大（{width_u64}×{max_height_u64} px），请减小单元格边长或设置较小的每张行数。"
        ));
    }

    let width = width_u64.min(u32::MAX as u64) as u32;
    let max_height = max_height_u64.min(u32::MAX as u64) as u32;

    if grid_mode {
        emit_log(format!(
            "[INFO] 宫格模式：{grid_cols} 列 × {grid_rows} 行，共 {} 张。",
            groups.len()
        ));
    }

    if !req.dry_run {
        let max_dim = match fmt {
            "webp" => Some(16383u32),
            "jpg" => Some(65535u32),
            _ => None,
        };
        if let Some(limit) = max_dim {
            if width > limit || max_height > limit {
                return Err(format!(
                    "目标格式 {} 单边上限为 {limit} px，当前拼图尺寸为 {width}×{max_height} px。请调小单元格边长/行数或改用 PNG。",
                    fmt.to_uppercase()
                ));
            }
        }
    }

    let colors: HashMap<String, [u8; 3]> = models
        .iter()
        .enumerate()
        .map(|(i, (name, _))| (name.clone(), model_color(i, models.len())))
        .collect();

    let ext = match fmt {
        "jpg" => ".jpg",
        "webp" => ".webp",
        _ => ".png",
    };
    let pad_width = groups.len().to_string().len().max(2);
    let mut generated: HashSet<PathBuf> = HashSet::new();
    let mut missing_count = 0usize;
    let mut error_count = 0usize;

    if req.dry_run {
        emit_log("[INFO] 预览模式：只列出计划，不渲染、不写文件。".into());
    }

    let total_groups = groups.len();
    for (idx, group) in groups.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("用户已取消拼图任务。".into());
        }

        let group_num = idx + 1;
        let height_u64 = if grid_mode {
            max_height_u64
        } else {
            (header_height as u64)
                .saturating_add(
                    (group.len() as u64)
                        .saturating_mul(label_height as u64 + tile as u64 + gap as u64),
                )
                .saturating_add(gap as u64)
        };
        let height = height_u64.min(u32::MAX as u64) as u32;
        let sheet_name = format!("{prefix}_{group_num:0pad_width$}{ext}");

        emit_progress(CollageProgress {
            current: idx,
            total: total_groups,
        });

        if req.dry_run {
            if req.flat {
                emit_log(format!(
                    "[PLAN] 平铺 {cell_count} 张图片 → {sheet_name}（{grid_cols}×{grid_rows} 宫格，{width_u64}×{height_u64}）"
                ));
            } else if grid_mode {
                let key = &group[0];
                let present = entries.get(key).map(|m| m.len()).unwrap_or(0);
                let flag = if present == models.len() {
                    String::new()
                } else {
                    format!("  [缺失 {}]", models.len() - present)
                };
                emit_log(format!(
                    "[PLAN] 第 {group_num}/{total_groups} 张 → {sheet_name}（{grid_cols}×{grid_rows} 宫格，{width_u64}×{height_u64}） - {key}{flag}"
                ));
            } else {
                emit_log(format!(
                    "[PLAN] 第 {group_num}/{total_groups} 张 → {sheet_name}（{} 行 × {} 列，{width_u64}×{height_u64}）",
                    group.len(),
                    models.len()
                ));
            }
            continue;
        }

        if (width as u64) * (height as u64) > 300_000_000 {
            emit_log(format!(
                "[WARN] 第 {group_num} 张尺寸达到 {width}×{height}，内存占用可能较高。"
            ));
        }
        emit_log(format!(
            "[PROCESS] 正在生成第 {group_num}/{total_groups} 张对比图……"
        ));

        let mut sheet = RgbImage::from_pixel(width, height, Rgb(BACKGROUND));

        if grid_mode {
            let key = &group[0];
            let mut y_start = gap;
            if req.show_labels && !req.flat {
                let fitted = fit_text(
                    label_font,
                    key,
                    label_size as f32,
                    (width.saturating_sub(2 * gap + 4)) as f32,
                );
                draw_text(
                    &mut sheet,
                    label_font,
                    &fitted,
                    (gap + 2) as i32,
                    (y_start + 2) as i32,
                    label_size as f32,
                    LABEL_TEXT,
                );
                y_start += label_height;
            }

            let cell_h = header_height + tile;
            let cells: Vec<(String, Option<PathBuf>)> = if req.flat {
                flat_images
                    .iter()
                    .map(|p| {
                        let rel = p
                            .strip_prefix(&base)
                            .unwrap_or(p)
                            .to_string_lossy()
                            .replace('\\', "/");
                        (rel, Some(p.clone()))
                    })
                    .collect()
            } else {
                models
                    .iter()
                    .map(|(mname, _)| {
                        let p = entries.get(key).and_then(|m| m.get(mname)).cloned();
                        (mname.clone(), p)
                    })
                    .collect()
            };

            for (cidx, (caption, img_path)) in cells.into_iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    return Err("用户已取消拼图任务。".into());
                }
                let r = (cidx / grid_cols) as u32;
                let c = (cidx % grid_cols) as u32;
                let x = gap + c * (tile + gap);
                let cell_y = y_start + r * (cell_h + gap);

                if req.flat && req.show_labels {
                    let fitted = fit_text(
                        label_font,
                        &caption,
                        label_size as f32,
                        tile.saturating_sub(4) as f32,
                    );
                    draw_text(
                        &mut sheet,
                        label_font,
                        &fitted,
                        (x + 2) as i32,
                        (cell_y + 2) as i32,
                        label_size as f32,
                        LABEL_TEXT,
                    );
                } else if !req.flat && req.show_header {
                    let color = *colors.get(&caption).unwrap_or(&LABEL_TEXT);
                    fill_rect(&mut sheet, x, cell_y, x + tile, cell_y + 5, color);
                    let fitted = fit_text(
                        title_font,
                        &caption,
                        title_size as f32,
                        tile.saturating_sub(12) as f32,
                    );
                    draw_text(
                        &mut sheet,
                        title_font,
                        &fitted,
                        (x + 6) as i32,
                        (cell_y + 7) as i32,
                        title_size as f32,
                        color,
                    );
                }

                let tile_y = cell_y + header_height;
                let (m_inc, e_inc) = paste_cell(
                    &mut sheet,
                    img_path.as_deref(),
                    x,
                    tile_y,
                    tile,
                    fit_cover,
                    title_font,
                    title_size as f32,
                    &emit_log,
                );
                missing_count += m_inc;
                error_count += e_inc;
            }
        } else {
            // 横向并排模式（<= 3 个模型）
            if req.show_header {
                for (col, (mname, _)) in models.iter().enumerate() {
                    let x = gap + col as u32 * (tile + gap);
                    let color = *colors.get(mname).unwrap_or(&LABEL_TEXT);
                    fill_rect(&mut sheet, x, 0, x + tile, 5, color);
                    let fitted = fit_text(
                        title_font,
                        mname,
                        title_size as f32,
                        tile.saturating_sub(12) as f32,
                    );
                    draw_text(
                        &mut sheet,
                        title_font,
                        &fitted,
                        (x + 6) as i32,
                        7,
                        title_size as f32,
                        color,
                    );
                }
            }

            let mut y = header_height;
            for key in group {
                if cancel.load(Ordering::Relaxed) {
                    return Err("用户已取消拼图任务。".into());
                }
                if req.show_labels {
                    let fitted = fit_text(
                        label_font,
                        key,
                        label_size as f32,
                        width.saturating_sub(2 * gap + 4) as f32,
                    );
                    draw_text(
                        &mut sheet,
                        label_font,
                        &fitted,
                        (gap + 2) as i32,
                        (y + 3) as i32,
                        label_size as f32,
                        LABEL_TEXT,
                    );
                    y += label_height;
                }

                for (col, (mname, _)) in models.iter().enumerate() {
                    let x = gap + col as u32 * (tile + gap);
                    let img_path = entries.get(key).and_then(|m| m.get(mname)).map(|p| p.as_path());
                    let (m_inc, e_inc) = paste_cell(
                        &mut sheet,
                        img_path,
                        x,
                        y,
                        tile,
                        fit_cover,
                        title_font,
                        title_size as f32,
                        &emit_log,
                    );
                    missing_count += m_inc;
                    error_count += e_inc;
                }

                y += tile + gap;
            }
        }

        let out_path = output_dir.join(&sheet_name);
        save_sheet(&sheet, &out_path, fmt, quality)?;
        generated.insert(canonical_or_raw(&out_path));
        emit_log(format!("[SUCCESS] 已保存：{}", out_path.display()));
    }

    emit_progress(CollageProgress {
        current: total_groups,
        total: total_groups,
    });

    if !req.dry_run && req.clean {
        let re_str = format!(r"(?i)^{}_\d+\.(png|jpg|webp)$", regex::escape(&prefix));
        if let Ok(re) = Regex::new(&re_str) {
            let mut removed = 0usize;
            if let Ok(read_dir) = fs::read_dir(&output_dir) {
                for entry in read_dir.flatten() {
                    let p = entry.path();
                    if !p.is_file() {
                        continue;
                    }
                    let name = entry.file_name().to_string_lossy().to_string();
                    if re.is_match(&name)
                        && !generated.contains(&canonical_or_raw(&p))
                        && fs::remove_file(&p).is_ok()
                    {
                        removed += 1;
                        emit_log(format!("[INFO] 已删除旧图：{name}"));
                    }
                }
            }
            if removed > 0 {
                emit_log(format!("[INFO] 共清理 {removed} 个旧文件。"));
            }
        }
    }

    if req.dry_run {
        emit_log(format!(
            "[DONE] 预览完成：共 {total_groups} 张对比图，未写入任何文件。"
        ));
    } else {
        emit_log(format!(
            "[DONE] 全部完成。共生成 {total_groups} 张对比图；缺失图片 {missing_count} 张；读取失败 {error_count} 张。"
        ));
    }

    Ok(CollageSummary {
        sheets: total_groups,
        models: models.into_iter().map(|(n, _)| n).collect(),
        layout: if grid_mode {
            format!("{grid_cols}x{grid_rows}")
        } else {
            format!("strip({cell_count})")
        },
        rows: if req.flat { grid_rows } else { keys.len() },
        flat: req.flat,
        images: if req.flat { Some(cell_count) } else { None },
        missing: missing_count,
        errors: error_count,
        output_dir: output_dir.to_string_lossy().to_string(),
        format: fmt.to_string(),
        dry_run: req.dry_run,
    })
}

#[allow(clippy::too_many_arguments)]
fn paste_cell(
    sheet: &mut RgbImage,
    image_path: Option<&Path>,
    x: u32,
    y: u32,
    tile: u32,
    fit_cover: bool,
    title_font: Option<&ab_glyph::FontRef<'_>>,
    title_size: f32,
    emit_log: &impl Fn(String),
) -> (usize, usize) {
    let mut missing_inc = 0usize;
    let mut error_inc = 0usize;

    if let Some(path) = image_path {
        match prepare_tile(path, tile, fit_cover) {
            Ok(tile_img) => {
                blit_rgb(sheet, &tile_img, x, y);
            }
            Err(err) => {
                error_inc = 1;
                fill_rect(sheet, x, y, x + tile, y + tile, ERROR_COLOR);
                draw_centered(
                    sheet,
                    title_font,
                    "Error",
                    (x as i32, y as i32, (x + tile) as i32, (y + tile) as i32),
                    title_size,
                    ERROR_TEXT,
                );
                emit_log(format!("[WARN] 图片读取失败：{}：{err}", path.display()));
            }
        }
    } else {
        missing_inc = 1;
        fill_rect(sheet, x, y, x + tile, y + tile, MISSING_COLOR);
        draw_centered(
            sheet,
            title_font,
            "Missing",
            (x as i32, y as i32, (x + tile) as i32, (y + tile) as i32),
            title_size,
            MISSING_TEXT,
        );
    }

    stroke_rect(sheet, x, y, tile, tile, BORDER_COLOR);
    (missing_inc, error_inc)
}

fn prepare_tile(path: &Path, tile: u32, fit_cover: bool) -> Result<RgbImage, String> {
    let img = decode_oriented_image(path)?;
    let w = img.width();
    let h = img.height();
    if w == 0 || h == 0 {
        return Err("图片尺寸无效".into());
    }

    // 已经是不透明 RGB8 时直通跳过 RGBA 转换；带透明通道时合成到 TILE_BACKGROUND
    let rgb_raw = match img {
        image::DynamicImage::ImageRgb8(rgb) => rgb.into_raw(),
        other => {
            let rgba = other.to_rgba8();
            let mut buf = Vec::with_capacity(w as usize * h as usize * 3);
            for px in rgba.pixels() {
                let a = px[3] as u32;
                if a == 255 {
                    buf.push(px[0]);
                    buf.push(px[1]);
                    buf.push(px[2]);
                } else {
                    let inv = 255 - a;
                    buf.push(((px[0] as u32 * a + TILE_BACKGROUND[0] as u32 * inv + 127) / 255) as u8);
                    buf.push(((px[1] as u32 * a + TILE_BACKGROUND[1] as u32 * inv + 127) / 255) as u8);
                    buf.push(((px[2] as u32 * a + TILE_BACKGROUND[2] as u32 * inv + 127) / 255) as u8);
                }
            }
            buf
        }
    };

    if fit_cover {
        // 直接在源图坐标系中计算居中裁剪框，一步缩放到 tile×tile，避免超长/超宽图先放大导致爆内存
        let side = (w.min(h)) as f64;
        let crop_x = (w as f64 - side) * 0.5;
        let crop_y = (h as f64 - side) * 0.5;
        let resized = resize_rgb_lanczos3_cropped(w, h, rgb_raw, tile, tile, Some((crop_x, crop_y, side, side)))?;
        return RgbImage::from_raw(tile, tile, resized)
            .ok_or_else(|| "构造裁剪图块失败".into());
    }

    // contain 模式：不放大超过原图，居中贴在 TILE_BACKGROUND 画布上
    let scale = (tile as f64 / w as f64)
        .min(tile as f64 / h as f64)
        .min(1.0);
    let new_w = ((w as f64 * scale).round() as u32).clamp(1, tile);
    let new_h = ((h as f64 * scale).round() as u32).clamp(1, tile);
    let resized = if new_w == w && new_h == h {
        rgb_raw
    } else {
        resize_rgb_lanczos3_cropped(w, h, rgb_raw, new_w, new_h, None)?
    };

    let mut canvas = RgbImage::from_pixel(tile, tile, Rgb(TILE_BACKGROUND));
    let ox = ((tile - new_w) / 2) as usize;
    let oy = ((tile - new_h) / 2) as usize;
    let nw = new_w as usize;
    let nh = new_h as usize;
    let dst_stride = tile as usize * 3;
    let src_stride = nw * 3;
    let dst_buf = canvas.as_mut();
    for cy in 0..nh {
        let src_off = cy * src_stride;
        let dst_off = (oy + cy) * dst_stride + ox * 3;
        dst_buf[dst_off..dst_off + src_stride]
            .copy_from_slice(&resized[src_off..src_off + src_stride]);
    }
    Ok(canvas)
}

std::thread_local! {
    static COLLAGE_RESIZER: std::cell::RefCell<Resizer> = std::cell::RefCell::new(Resizer::new());
}

fn resize_rgb_lanczos3_cropped(
    src_w: u32,
    src_h: u32,
    src_bytes: Vec<u8>,
    dst_w: u32,
    dst_h: u32,
    crop: Option<(f64, f64, f64, f64)>,
) -> Result<Vec<u8>, String> {
    let src = Image::from_vec_u8(src_w, src_h, src_bytes, PixelType::U8x3)
        .map_err(|e| format!("创建缩放源图失败：{e}"))?;
    let mut dst = Image::new(dst_w, dst_h, PixelType::U8x3);
    let mut opts = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3));
    if let Some((cx, cy, cw, ch)) = crop {
        opts = opts.crop(cx, cy, cw, ch);
    }
    COLLAGE_RESIZER.with(|cell| {
        cell.borrow_mut()
            .resize(&src, &mut dst, Some(&opts))
            .map_err(|e| format!("Lanczos3 缩放失败：{e}"))
    })?;
    Ok(dst.into_vec())
}

fn blit_rgb(dst: &mut RgbImage, src: &RgbImage, ox: u32, oy: u32) {
    let sw = src.width();
    let sh = src.height();
    let dw = dst.width();
    let dh = dst.height();
    if ox >= dw || oy >= dh {
        return;
    }
    let copy_w = sw.min(dw - ox) as usize;
    let copy_h = sh.min(dh - oy) as usize;
    let row_bytes = copy_w * 3;
    let src_stride = sw as usize * 3;
    let dst_stride = dw as usize * 3;
    let ox_bytes = ox as usize * 3;
    let src_raw = src.as_raw();
    let dst_raw = dst.as_mut();
    for y in 0..copy_h {
        let s = y * src_stride;
        let d = (oy as usize + y) * dst_stride + ox_bytes;
        dst_raw[d..d + row_bytes].copy_from_slice(&src_raw[s..s + row_bytes]);
    }
}

fn save_sheet(sheet: &RgbImage, output_path: &Path, fmt: &str, quality: u8) -> Result<(), String> {
    use std::io::Write;
    let file_name = output_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("sheet");
    let tmp_path =
        output_path.with_file_name(format!(".{file_name}.{}.tmp", uuid::Uuid::new_v4().simple()));

    let write_res: Result<(), String> = (|| {
        let file = File::create(&tmp_path)
            .map_err(|e| format!("创建临时输出文件失败（{}）：{e}", tmp_path.display()))?;
        let mut writer = BufWriter::new(file);

        match fmt {
            "jpg" => JpegEncoder::new_with_quality(&mut writer, quality)
                .write_image(sheet.as_raw(), sheet.width(), sheet.height(), ColorType::Rgb8.into())
                .map_err(|e| format!("编码 JPEG 失败：{e}"))?,
            "webp" => WebPEncoder::new_lossless(&mut writer)
                .write_image(sheet.as_raw(), sheet.width(), sheet.height(), ColorType::Rgb8.into())
                .map_err(|e| format!("编码 WebP 失败：{e}"))?,
            _ => PngEncoder::new(&mut writer)
                .write_image(sheet.as_raw(), sheet.width(), sheet.height(), ColorType::Rgb8.into())
                .map_err(|e| format!("编码 PNG 失败：{e}"))?,
        }
        writer
            .flush()
            .map_err(|e| format!("写入输出文件失败（{}）：{e}", output_path.display()))
    })();

    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }

    if let Err(e) = fs::rename(&tmp_path, output_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("替换输出文件失败（{}）：{e}", output_path.display()));
    }
    Ok(())
}

fn build_index(
    models: &[(String, PathBuf)],
    match_stem: bool,
    emit_log: &impl Fn(String),
) -> HashMap<String, HashMap<String, PathBuf>> {
    let mut entries: HashMap<String, HashMap<String, PathBuf>> = HashMap::new();
    let mut display_names: BTreeMap<String, String> = BTreeMap::new();

    for (model_name, model_dir) in models {
        let Ok(read_dir) = fs::read_dir(model_dir) else {
            emit_log(format!("[WARN] 无法读取模型目录：{}", model_dir.display()));
            continue;
        };
        let mut items: Vec<PathBuf> = read_dir.flatten().map(|e| e.path()).collect();
        items.sort_by(|a, b| {
            let na = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
            let nb = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
            natural_cmp(na, nb)
        });

        for item in items {
            if !item.is_file() || !matches_ext(&item, ALL_IMAGE_EXTS) {
                continue;
            }
            let raw_key = if match_stem {
                item.file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_string()
            } else {
                item.file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_string()
            };
            let norm_key = raw_key.to_lowercase();
            let display_key = display_names
                .entry(norm_key)
                .or_insert_with(|| raw_key.clone())
                .clone();

            let bucket = entries.entry(display_key).or_default();
            if bucket.contains_key(model_name) {
                emit_log(format!(
                    "[WARN] 模型 {model_name} 中存在同名文件，已忽略：{}",
                    item.file_name().and_then(|s| s.to_str()).unwrap_or("")
                ));
            } else {
                bucket.insert(model_name.clone(), item);
            }
        }
    }

    entries
}

fn collect_flat_images(base: &Path, output_dir: &Path) -> Vec<PathBuf> {
    let excl_out = canonical_or_raw(output_dir);
    let excl_default = canonical_or_raw(&base.join("_output"));
    let mut images = Vec::new();

    for entry in WalkDir::new(base).into_iter().filter_entry(|e| {
        if e.depth() == 0 {
            return true;
        }
        if e.file_type().is_dir() {
            let c = canonical_or_raw(e.path());
            if c == excl_out || c == excl_default {
                return false;
            }
        }
        true
    }) {
        let Ok(entry) = entry else { continue };
        if entry.file_type().is_file() && matches_ext(entry.path(), ALL_IMAGE_EXTS) {
            images.push(entry.path().to_path_buf());
        }
    }

    images.sort_by(|a, b| {
        let ra = a.strip_prefix(base).unwrap_or(a).to_string_lossy();
        let rb = b.strip_prefix(base).unwrap_or(b).to_string_lossy();
        natural_cmp(&ra, &rb)
    });
    images
}

fn resolve_output_dir(base: &Path, out_arg: &str) -> PathBuf {
    let trimmed = out_arg.trim();
    if trimmed.is_empty() {
        return base.join("_output");
    }
    let cand = PathBuf::from(trimmed);
    if cand.is_absolute() {
        cand
    } else {
        base.join(cand)
    }
}

fn canonical_or_raw(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

fn model_color(index: usize, total: usize) -> [u8; 3] {
    let hue = index as f64 / (total.max(1) as f64);
    hls_to_rgb(hue, 0.42, 0.55)
}

fn hls_to_rgb(h: f64, l: f64, s: f64) -> [u8; 3] {
    if s == 0.0 {
        let v = (l * 255.0).round() as u8;
        return [v, v, v];
    }
    let m2 = if l <= 0.5 {
        l * (1.0 + s)
    } else {
        l + s - (l * s)
    };
    let m1 = 2.0 * l - m2;
    let v = |mut hue: f64| -> u8 {
        hue = hue.rem_euclid(1.0);
        let c = if hue < 1.0 / 6.0 {
            m1 + (m2 - m1) * hue * 6.0
        } else if hue < 0.5 {
            m2
        } else if hue < 2.0 / 3.0 {
            m1 + (m2 - m1) * (2.0 / 3.0 - hue) * 6.0
        } else {
            m1
        };
        (c * 255.0).round().clamp(0.0, 255.0) as u8
    };
    [v(h + 1.0 / 3.0), v(h), v(h - 1.0 / 3.0)]
}
