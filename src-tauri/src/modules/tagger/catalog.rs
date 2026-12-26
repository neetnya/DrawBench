use super::models::ModelInfo;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// 扫描目录中所有「onnx + 同名 csv」成对存在的模型，按体积降序排列。
pub fn scan_models(models_dir: &Path) -> Vec<ModelInfo> {
    let mut list = Vec::new();
    if !models_dir.is_dir() {
        return list;
    }

    let Ok(entries) = fs::read_dir(models_dir) else {
        return list;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_onnx = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|e| e.eq_ignore_ascii_case("onnx"))
            .unwrap_or(false);
        if !is_onnx {
            continue;
        }

        let csv = path.with_extension("csv");
        if !csv.is_file() {
            continue;
        }

        let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let display_name = format!("{name}  ({} MB)", size / 1024 / 1024);

        list.push(ModelInfo {
            name,
            onnx_path: path.to_string_lossy().to_string(),
            csv_path: csv.to_string_lossy().to_string(),
            onnx_size: size,
            display_name,
        });
    }

    list.sort_by_key(|a| std::cmp::Reverse(a.onnx_size));
    list
}

/// 猜测本机可能已有的 WD14 模型来源目录。
pub fn guess_model_sources(app_dir: &Path) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut candidates: Vec<PathBuf> = Vec::new();

    fn add_dir(p: PathBuf, seen: &mut HashSet<String>, candidates: &mut Vec<PathBuf>) {
        if p.is_dir() {
            let key = p.to_string_lossy().to_ascii_lowercase();
            if seen.insert(key) {
                candidates.push(p);
            }
        }
    }

    fn add_under(root: &Path, seen: &mut HashSet<String>, candidates: &mut Vec<PathBuf>) {
        add_dir(root.to_path_buf(), seen, candidates);
        add_dir(root.join("models"), seen, candidates);
        add_dir(root.join("ComfyUI-WD14-Tagger").join("models"), seen, candidates);
        add_dir(root.join("WD14-Tagger").join("models"), seen, candidates);
        add_dir(
            root.join("ComfyUI")
                .join("custom_nodes")
                .join("ComfyUI-WD14-Tagger")
                .join("models"),
            seen,
            candidates,
        );
        add_dir(root.join("ComfyUI").join("models").join("wd14"), seen, candidates);
    }

    let mut cur = Some(app_dir);
    for _ in 0..=6 {
        if let Some(d) = cur {
            add_under(d, &mut seen, &mut candidates);
            cur = d.parent();
        } else {
            break;
        }
    }

    for special in [dirs::desktop_dir(), dirs::document_dir(), dirs::home_dir()]
        .into_iter()
        .flatten()
    {
        add_under(&special, &mut seen, &mut candidates);
        add_dir(
            special
                .join("Downloads")
                .join("ComfyUI-WD14-Tagger")
                .join("models"),
            &mut seen,
            &mut candidates,
        );
        add_dir(
            special.join("Downloads").join("WD14-Tagger").join("models"),
            &mut seen,
            &mut candidates,
        );
    }

    let own_models = app_dir.join("models");
    let own_models_canon = fs::canonicalize(&own_models).ok();
    let is_own_models = |p: &Path| -> bool {
        if let (Some(ref oc), Ok(pc)) = (&own_models_canon, fs::canonicalize(p)) {
            return &pc == oc;
        }
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .eq_ignore_ascii_case(
                own_models
                    .to_string_lossy()
                    .replace('/', "\\")
                    .trim_end_matches('\\'),
            )
    };

    candidates
        .into_iter()
        .filter(|d| !is_own_models(d) && !scan_models(d).is_empty())
        .map(|d| d.to_string_lossy().to_string())
        .collect()
}
