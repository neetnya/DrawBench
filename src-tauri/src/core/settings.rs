use crate::core::logging;
use parking_lot::Mutex;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{Map, Value};
use std::fs;
use std::path::PathBuf;
use uuid::Uuid;

/// 统一的 settings.json（位于 data\ 下）。各模块各占一个段，互不覆盖。
/// 写盘采用临时文件原子替换，避免中途崩溃损坏原有配置。
pub struct SettingsStore {
    path: PathBuf,
    sections: Mutex<Map<String, Value>>,
}

impl SettingsStore {
    pub fn open(path: PathBuf) -> Self {
        let sections = load_sections(&path);
        Self {
            path,
            sections: Mutex::new(sections),
        }
    }

    pub fn get<T: DeserializeOwned>(&self, section: &str) -> Option<T> {
        let guard = self.sections.lock();
        let value = find_section_ci(&guard, section)?;
        match serde_json::from_value(value.clone()) {
            Ok(parsed) => Some(parsed),
            Err(e) => {
                logging::error(&format!("解析配置段 [{section}] 失败：{e}"));
                None
            }
        }
    }

    pub fn set<T: Serialize>(&self, section: &str, value: &T) -> Result<(), String> {
        let json_val = serde_json::to_value(value)
            .map_err(|e| format!("序列化配置段 [{section}] 失败：{e}"))?;

        let mut guard = self.sections.lock();
        // 大小写不敏感替换已有键，避免同一段出现重复大小写变体
        let existing_key = guard
            .keys()
            .find(|k| k.eq_ignore_ascii_case(section))
            .cloned();
        if let Some(key) = existing_key {
            guard.insert(key, json_val);
        } else {
            guard.insert(section.to_string(), json_val);
        }

        save_sections(&self.path, &guard)
    }
}

fn find_section_ci<'a>(map: &'a Map<String, Value>, section: &str) -> Option<&'a Value> {
    if let Some(v) = map.get(section) {
        return Some(v);
    }
    map.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(section))
        .map(|(_, v)| v)
}

fn load_sections(path: &PathBuf) -> Map<String, Value> {
    let Ok(content) = fs::read_to_string(path) else {
        return Map::new();
    };
    let content = content.trim_start_matches('\u{feff}');
    match serde_json::from_str::<Value>(content) {
        Ok(Value::Object(map)) => map,
        Ok(_) => Map::new(),
        Err(e) => {
            logging::error(&format!("读取配置文件失败（{}）：{e}", path.display()));
            Map::new()
        }
    }
}

fn save_sections(path: &PathBuf, sections: &Map<String, Value>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("创建配置目录失败（{}）：{e}", parent.display()))?;
    }

    let bytes = serde_json::to_vec_pretty(&Value::Object(sections.clone()))
        .map_err(|e| format!("序列化配置失败：{e}"))?;

    let tmp_name = format!(
        "{}.{}.tmp",
        path.file_name().and_then(|s| s.to_str()).unwrap_or("settings.json"),
        Uuid::new_v4().simple()
    );
    let tmp_path = path.with_file_name(tmp_name);

    fs::write(&tmp_path, bytes)
        .map_err(|e| format!("写入临时配置文件失败（{}）：{e}", tmp_path.display()))?;

    if let Err(e) = fs::rename(&tmp_path, path) {
        // Windows 上目标存在时 rename 偶尔失败，回退先删后移（或直接覆盖）
        let _ = fs::remove_file(path);
        if let Err(e2) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("替换配置文件失败：{e} / {e2}"));
        }
    }

    Ok(())
}
