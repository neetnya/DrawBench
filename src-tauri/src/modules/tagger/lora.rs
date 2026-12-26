use crate::core::scanner::{matches_ext, scan_images, ScanOptions, TAGGABLE_EXTS};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoraImageCaption {
    pub path: String,
    pub file_name: String,
    pub has_txt: bool,
    pub tags: Vec<String>,
    #[serde(default)]
    pub read_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoraCaptionSaveItem {
    pub path: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoraSaveSummary {
    pub saved: usize,
    pub failed: usize,
    pub failed_paths: Vec<String>,
    pub errors: Vec<String>,
}

/// 将单个 WD14 原始标签转为 Anima LoRA 训练规范：
/// 小写、下划线转空格（保留 score_* 评分标签的下划线）、不转义括号。
pub fn format_anima_tag(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("score_") {
        lower
    } else {
        lower.replace('_', " ")
    }
}

/// 与前端 `normalizeTagKey` 完全一致的归一化键：
/// 去除首尾空白、反转义 `\(` `\)`、转小写，非 `score_` 标签将下划线转空格。
pub fn normalize_tag_key(raw: &str) -> String {
    let normalized = raw
        .trim()
        .replace(r"\(", "(")
        .replace(r"\)", ")")
        .to_lowercase();
    if normalized.is_empty() {
        return String::new();
    }
    if normalized.starts_with("score_") {
        normalized
    } else {
        normalized.replace('_', " ")
    }
}

/// 将逗号/中文逗号/换行分隔的标签文本解析为去重保序的标签列表。
pub fn parse_caption_tags(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for part in text.split([',', '，', '\r', '\n']) {
        let cleaned = part.trim();
        if cleaned.is_empty() {
            continue;
        }
        let key = normalize_tag_key(cleaned);
        if !key.is_empty() && seen.insert(key) {
            out.push(cleaned.to_string());
        }
    }
    out
}

fn read_caption_file(txt_path: &Path) -> Result<String, String> {
    let bytes = fs::read(txt_path).map_err(|e| format!("读取 .txt 失败：{e}"))?;
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let payload = &bytes[2..];
        if !payload.len().is_multiple_of(2) {
            return Err("UTF-16LE .txt 字节长度异常，已跳过以防覆写原文件".into());
        }
        let units: Vec<u16> = payload
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        return String::from_utf16(&units)
            .map_err(|_| "UTF-16LE .txt 解码失败，已跳过以防覆写原文件".into());
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let payload = &bytes[2..];
        if !payload.len().is_multiple_of(2) {
            return Err("UTF-16BE .txt 字节长度异常，已跳过以防覆写原文件".into());
        }
        let units: Vec<u16> = payload
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes(*c))
            .collect();
        return String::from_utf16(&units)
            .map_err(|_| "UTF-16BE .txt 解码失败，已跳过以防覆写原文件".into());
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| "原 .txt 非 UTF-8 编码（可能为 GBK），已跳过以防覆写丢失原标签".to_string())?;
    Ok(text.trim_start_matches('\u{feff}').to_string())
}

fn write_text_atomic(target: &Path, content: &str) -> Result<(), String> {
    let file_name = target
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("caption.txt");
    let tmp_path = target.with_file_name(format!(".{file_name}.{}.tmp", Uuid::new_v4().simple()));
    fs::write(&tmp_path, content.as_bytes()).map_err(|e| e.to_string())?;
    if let Err(e) = fs::rename(&tmp_path, target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(e.to_string());
    }
    Ok(())
}

/// 扫描当前选中文件夹（平铺单层，符合 Anima 训练集要求），并读取已有的同名 .txt 标签。
pub fn scan_lora_folder(folder: &Path) -> Result<Vec<LoraImageCaption>, String> {
    if !folder.is_dir() {
        return Err(format!("所选路径不是有效文件夹：{}", folder.display()));
    }

    let files = scan_images(
        folder,
        &ScanOptions {
            recursive: false,
            extensions: TAGGABLE_EXTS,
            skip_underscore_dirs: false,
        },
    );

    let mut out = Vec::with_capacity(files.len());
    for img_path in files {
        let file_name = img_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let txt_path = img_path.with_extension("txt");
        let (has_txt, tags, read_error) = if txt_path.is_file() {
            match read_caption_file(&txt_path) {
                Ok(clean) => (true, parse_caption_tags(&clean), None),
                Err(err) => (true, Vec::new(), Some(err)),
            }
        } else {
            (false, Vec::new(), None)
        };

        out.push(LoraImageCaption {
            path: img_path.to_string_lossy().to_string(),
            file_name,
            has_txt,
            tags,
            read_error,
        });
    }

    Ok(out)
}

/// 对当前文件夹的打标结果批量剔除指定标签、在开头添加触发词前缀，并覆盖写入同名 UTF-8 .txt（不进入 results.csv）。
pub fn commit_lora_captions(
    items: &[LoraCaptionSaveItem],
    removed_tags: &[String],
    prefix: &str,
) -> LoraSaveSummary {
    let removed_set: HashSet<String> = removed_tags
        .iter()
        .map(|t| normalize_tag_key(t))
        .filter(|t| !t.is_empty())
        .collect();

    let prefix_tokens = parse_caption_tags(prefix);

    let mut saved = 0usize;
    let mut failed = 0usize;
    let mut failed_paths = Vec::new();
    let mut errors = Vec::new();
    let mut written_targets: HashSet<String> = HashSet::new();

    for item in items {
        let img_path = Path::new(item.path.trim());
        if item.path.trim().is_empty()
            || !img_path.is_file()
            || !matches_ext(img_path, TAGGABLE_EXTS)
        {
            failed += 1;
            failed_paths.push(item.path.clone());
            errors.push(format!("无效或不存在的图片路径：{}", item.path));
            continue;
        }

        let txt_path = img_path.with_extension("txt");
        let target_key = txt_path.to_string_lossy().replace('/', "\\").to_lowercase();
        if !written_targets.insert(target_key) {
            failed += 1;
            failed_paths.push(item.path.clone());
            errors.push(format!(
                "同名不同后缀图片映射到同一个标注文件，已跳过防覆盖：{}",
                txt_path.display()
            ));
            continue;
        }

        let mut final_tags: Vec<String> = Vec::with_capacity(prefix_tokens.len() + item.tags.len());
        let mut seen: HashSet<String> = HashSet::new();

        for p in &prefix_tokens {
            let key = normalize_tag_key(p);
            if !key.is_empty() && seen.insert(key) {
                final_tags.push(p.clone());
            }
        }

        for raw in &item.tags {
            let t = raw.trim();
            if t.is_empty() {
                continue;
            }
            let key = normalize_tag_key(t);
            if key.is_empty() || removed_set.contains(&key) {
                continue;
            }
            if seen.insert(key) {
                final_tags.push(t.to_string());
            }
        }

        // Anima 严格要求逗号+空格分隔（", "），无 BOM UTF-8，原子覆盖同名 .txt
        let content = final_tags.join(", ");
        match write_text_atomic(&txt_path, &content) {
            Ok(()) => saved += 1,
            Err(e) => {
                failed += 1;
                failed_paths.push(item.path.clone());
                errors.push(format!("{}: {e}", txt_path.display()));
            }
        }
    }

    LoraSaveSummary {
        saved,
        failed,
        failed_paths,
        errors,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_tag_key_matches_frontend() {
        assert_eq!(normalize_tag_key("blue_hair"), "blue hair");
        assert_eq!(normalize_tag_key(r"foo_\(bar\)"), "foo (bar)");
        assert_eq!(normalize_tag_key("score_7_up"), "score_7_up");
        assert_eq!(normalize_tag_key("  1GIRL  "), "1girl");
    }

    #[test]
    fn parse_caption_tags_handles_chinese_comma_and_dedupes() {
        let tags = parse_caption_tags("my_char，1girl, my char\nblue_hair, blue hair");
        assert_eq!(tags, vec!["my_char", "1girl", "blue_hair"]);
    }

    #[test]
    fn commit_lora_captions_removes_normalized_underscores_and_dedupes_prefix() {
        let dir = std::env::temp_dir().join(format!(
            "drawbench_lora_test_{}_{}",
            std::process::id(),
            Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        let img = dir.join("sample.png");
        fs::write(&img, b"fake png").unwrap();
        let txt = dir.join("sample.txt");

        let summary = commit_lora_captions(
            &[LoraCaptionSaveItem {
                path: img.to_string_lossy().to_string(),
                tags: vec![
                    "blue_hair".into(),
                    r"foo_\(bar\)".into(),
                    "my_char".into(),
                    "1girl".into(),
                ],
            }],
            &["blue hair".into(), "foo (bar)".into()],
            "my char，score_7",
        );

        assert_eq!(summary.saved, 1);
        assert_eq!(summary.failed, 0);
        let written = fs::read_to_string(&txt).unwrap();
        assert_eq!(written, "my char, score_7, 1girl");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_lora_folder_flags_invalid_utf8_txt_as_read_error() {
        let dir = std::env::temp_dir().join(format!(
            "drawbench_lora_gbk_{}_{}",
            std::process::id(),
            Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.png"), b"img").unwrap();
        // 非法 UTF-8 字节（模拟 GBK 编码）
        fs::write(dir.join("a.txt"), [0xC4u8, 0xE3, 0xBA, 0xC3]).unwrap();

        let scanned = scan_lora_folder(&dir).unwrap();
        assert_eq!(scanned.len(), 1);
        assert!(scanned[0].has_txt);
        assert!(scanned[0].tags.is_empty());
        assert!(scanned[0].read_error.is_some());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn commit_lora_captions_rejects_non_image_and_stem_collision() {
        let dir = std::env::temp_dir().join(format!(
            "drawbench_lora_guard_{}_{}",
            std::process::id(),
            Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        let png = dir.join("dup.png");
        let jpg = dir.join("dup.jpg");
        let note = dir.join("notes.md");
        fs::write(&png, b"1").unwrap();
        fs::write(&jpg, b"2").unwrap();
        fs::write(&note, b"keep").unwrap();

        let summary = commit_lora_captions(
            &[
                LoraCaptionSaveItem {
                    path: png.to_string_lossy().to_string(),
                    tags: vec!["1girl".into()],
                },
                LoraCaptionSaveItem {
                    path: jpg.to_string_lossy().to_string(),
                    tags: vec!["1boy".into()],
                },
                LoraCaptionSaveItem {
                    path: note.to_string_lossy().to_string(),
                    tags: vec!["bad".into()],
                },
            ],
            &[],
            "",
        );

        assert_eq!(summary.saved, 1);
        assert_eq!(summary.failed, 2);
        assert_eq!(fs::read_to_string(dir.join("dup.txt")).unwrap(), "1girl");
        assert!(!dir.join("notes.txt").exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
