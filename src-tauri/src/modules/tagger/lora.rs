use crate::core::scanner::{scan_images, ScanOptions, TAGGABLE_EXTS};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoraImageCaption {
    pub path: String,
    pub file_name: String,
    pub has_txt: bool,
    pub tags: Vec<String>,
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
        let (has_txt, tags) = if txt_path.is_file() {
            match fs::read_to_string(&txt_path) {
                Ok(content) => {
                    let clean = content.trim_start_matches('\u{feff}');
                    (true, parse_caption_tags(clean))
                }
                Err(_) => (true, Vec::new()),
            }
        } else {
            (false, Vec::new())
        };

        out.push(LoraImageCaption {
            path: img_path.to_string_lossy().to_string(),
            file_name,
            has_txt,
            tags,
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

    for item in items {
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

        // Anima 严格要求逗号+空格分隔（", "），无 BOM UTF-8，直接覆盖同名 .txt
        let content = final_tags.join(", ");
        let txt_path = Path::new(&item.path).with_extension("txt");
        match fs::write(&txt_path, content.as_bytes()) {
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
            "drawbench_lora_test_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        let img = dir.join("sample.png");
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
}
