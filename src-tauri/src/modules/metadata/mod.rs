pub mod container;
pub mod exif;
pub mod models;
pub mod parsers;

use crate::core::scanner::{scan_images, ScanOptions, METADATA_EXTS};
use models::ImageTagInfo;
use std::path::Path;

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
