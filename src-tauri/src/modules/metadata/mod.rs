pub mod container;
pub mod exif;
pub mod models;
pub mod parsers;

use crate::core::scanner::{matches_ext, scan_images, ScanOptions, METADATA_EXTS};
use models::ImageTagInfo;
use std::collections::HashSet;
use std::path::Path;
use uuid::Uuid;

pub fn inspect_image(path: &Path) -> ImageTagInfo {
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    let file_path = path.to_string_lossy().to_string();
    if path.is_dir() {
        return ImageTagInfo {
            file_path,
            file_name,
            file_size: 0,
            is_directory: true,
            pixel_width: None,
            pixel_height: None,
            parameters: models::GenerationParameters::default(),
            error: Some("目标为文件夹".into()),
        };
    }
    let file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);

    let (pixel_width, pixel_height) = image::ImageReader::open(path)
        .ok()
        .and_then(|r| r.with_guessed_format().ok())
        .and_then(|r| r.into_dimensions().ok())
        .map(|(w, h)| (Some(w), Some(h)))
        .unwrap_or((None, None));

    match container::read_text_chunks(path) {
        Ok(chunks) => {
            let mut params = parsers::parse_parameters(&chunks);
            if params.width.is_none() {
                params.width = pixel_width.map(|v| v as i32);
            }
            if params.height.is_none() {
                params.height = pixel_height.map(|v| v as i32);
            }
            ImageTagInfo {
                file_path,
                file_name,
                file_size,
                is_directory: false,
                pixel_width,
                pixel_height,
                parameters: params,
                error: None,
            }
        }
        Err(err) => ImageTagInfo {
            file_path,
            file_name,
            file_size,
            is_directory: false,
            pixel_width,
            pixel_height,
            parameters: models::GenerationParameters {
                source: "读取失败".into(),
                ..Default::default()
            },
            error: Some(err),
        },
    }
}

pub fn scan_folder_metadata(folder: &Path, recursive: bool) -> Vec<ImageTagInfo> {
    let files = scan_images(
        folder,
        &ScanOptions {
            recursive,
            extensions: METADATA_EXTS,
            skip_underscore_dirs: false,
        },
    );
    files.iter().map(|p| inspect_image(p)).collect()
}

pub fn export_positive_txts(
    items: &[models::PositiveTxtExportItem],
    overwrite: bool,
) -> models::PositiveTxtExportSummary {
    let mut saved = 0usize;
    let mut skipped_empty = 0usize;
    let mut skipped_existing = 0usize;
    let mut failed = 0usize;
    let mut errors = Vec::new();
    let mut written_targets: HashSet<String> = HashSet::new();

    for item in items {
        let content = item.positive_prompt.trim();
        if content.is_empty() {
            skipped_empty += 1;
            continue;
        }
        let img_path = Path::new(item.file_path.trim());
        if item.file_path.trim().is_empty()
            || !img_path.is_file()
            || !matches_ext(img_path, METADATA_EXTS)
        {
            failed += 1;
            errors.push(format!("无效或不存在的图片路径：{}", item.file_path));
            continue;
        }
        let txt_path = img_path.with_extension("txt");
        let target_key = txt_path.to_string_lossy().replace('/', "\\").to_lowercase();
        if !written_targets.insert(target_key) {
            failed += 1;
            errors.push(format!(
                "同名不同后缀图片映射到同一个标注文件，已跳过防覆盖：{}",
                txt_path.display()
            ));
            continue;
        }
        if !overwrite && txt_path.exists() {
            skipped_existing += 1;
            continue;
        }
        let file_name = txt_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("caption.txt");
        let tmp_path =
            txt_path.with_file_name(format!(".{file_name}.{}.tmp", Uuid::new_v4().simple()));
        let write_res = std::fs::write(&tmp_path, content.as_bytes()).and_then(|()| {
            std::fs::rename(&tmp_path, &txt_path).inspect_err(|_| {
                let _ = std::fs::remove_file(&tmp_path);
            })
        });
        match write_res {
            Ok(()) => saved += 1,
            Err(e) => {
                let _ = std::fs::remove_file(&tmp_path);
                failed += 1;
                errors.push(format!("{}: {e}", txt_path.display()));
            }
        }
    }

    models::PositiveTxtExportSummary {
        saved,
        skipped_empty,
        skipped_existing,
        failed,
        errors,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_positive_txts_guards_non_images_and_stem_collisions() {
        let dir = std::env::temp_dir().join(format!(
            "drawbench_meta_export_{}_{}",
            std::process::id(),
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("001.png");
        let jpg = dir.join("001.jpg");
        let md = dir.join("readme.md");
        std::fs::write(&png, b"png").unwrap();
        std::fs::write(&jpg, b"jpg").unwrap();
        std::fs::write(&md, b"md").unwrap();

        let summary = export_positive_txts(
            &[
                models::PositiveTxtExportItem {
                    file_path: png.to_string_lossy().to_string(),
                    positive_prompt: "1girl, solo".into(),
                },
                models::PositiveTxtExportItem {
                    file_path: jpg.to_string_lossy().to_string(),
                    positive_prompt: "1boy".into(),
                },
                models::PositiveTxtExportItem {
                    file_path: md.to_string_lossy().to_string(),
                    positive_prompt: "bad".into(),
                },
            ],
            true,
        );

        assert_eq!(summary.saved, 1);
        assert_eq!(summary.failed, 2);
        assert_eq!(
            std::fs::read_to_string(dir.join("001.txt")).unwrap(),
            "1girl, solo"
        );
        assert!(!dir.join("readme.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
