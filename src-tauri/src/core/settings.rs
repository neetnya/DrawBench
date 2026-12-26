use crate::core::logging;
use parking_lot::Mutex;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use uuid::Uuid;

struct SettingsInner {
    sections: Map<String, Value>,
    load_error: Option<String>,
}

/// 统一的 settings.json（位于 data\ 下）。各模块各占一个段，互不覆盖。
/// 写盘采用临时文件原子替换，避免中途崩溃损坏原有配置。
pub struct SettingsStore {
    path: PathBuf,
    inner: Mutex<SettingsInner>,
}

impl SettingsStore {
    pub fn open(path: PathBuf) -> Self {
        let inner = load_sections(&path);
        Self {
            path,
            inner: Mutex::new(inner),
        }
    }

    pub fn get<T: DeserializeOwned>(&self, section: &str) -> Option<T> {
        let mut guard = self.inner.lock();
        if guard.load_error.is_some() {
            let reloaded = load_sections(&self.path);
            if reloaded.load_error.is_none() {
                *guard = reloaded;
            }
        }
        let value = find_section_ci(&guard.sections, section)?;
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

        let mut guard = self.inner.lock();
        if let Some(ref prev_err) = guard.load_error {
            // 尝试重读原有配置，避免临时文件占用后用单段配置覆盖整个 settings.json
            let reloaded = load_sections(&self.path);
            if let Some(err) = reloaded.load_error {
                return Err(format!(
                    "无法读取原有配置文件，已中止保存以免覆盖其它模块配置（{prev_err} / {err}）"
                ));
            }
            *guard = reloaded;
        }

        // 先在副本上更新并落盘，写盘成功后再提交到内存，避免失败时内存与磁盘分叉
        let mut next_sections = guard.sections.clone();
        let existing_key = next_sections
            .keys()
            .find(|k| k.eq_ignore_ascii_case(section))
            .cloned();
        if let Some(key) = existing_key {
            next_sections.insert(key, json_val);
        } else {
            next_sections.insert(section.to_string(), json_val);
        }

        save_sections(&self.path, &next_sections)?;
        guard.sections = next_sections;
        Ok(())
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

fn load_sections(path: &Path) -> SettingsInner {
    if !path.exists() {
        return SettingsInner {
            sections: Map::new(),
            load_error: None,
        };
    }

    let content = match fs::read_to_string(path) {
        Ok(c) => c,
        Err(e) => {
            let msg = format!("读取配置文件失败（{}）：{e}", path.display());
            logging::error(&msg);
            return SettingsInner {
                sections: Map::new(),
                load_error: Some(msg),
            };
        }
    };

    let content = content.trim_start_matches('\u{feff}');
    if content.trim().is_empty() {
        return SettingsInner {
            sections: Map::new(),
            load_error: None,
        };
    }

    match serde_json::from_str::<Value>(content) {
        Ok(Value::Object(map)) => SettingsInner {
            sections: map,
            load_error: None,
        },
        Ok(_) => {
            let load_error = backup_corrupt_file(path).err();
            SettingsInner {
                sections: Map::new(),
                load_error,
            }
        }
        Err(e) => {
            logging::error(&format!(
                "配置文件 JSON 格式损坏（{}）：{e}，尝试备份原文件",
                path.display()
            ));
            let load_error = backup_corrupt_file(path).err();
            SettingsInner {
                sections: Map::new(),
                load_error,
            }
        }
    }
}

fn backup_corrupt_file(path: &Path) -> Result<(), String> {
    let ts = chrono::Local::now().format("%Y%m%d_%H%M%S");
    let bak = path.with_file_name(format!(
        "{}.corrupt.{ts}.bak",
        path.file_name().and_then(|s| s.to_str()).unwrap_or("settings.json")
    ));
    fs::copy(path, &bak)
        .map(|_| ())
        .map_err(|e| format!("备份损坏配置文件失败（{}）：{e}", bak.display()))
}

fn save_sections(path: &Path, sections: &Map<String, Value>) -> Result<(), String> {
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

    let mut last_err = None;
    for attempt in 0..4 {
        match fs::rename(&tmp_path, path) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                if attempt < 3 {
                    std::thread::sleep(Duration::from_millis(35 * (attempt as u64 + 1)));
                }
            }
        }
    }

    let _ = fs::remove_file(&tmp_path);
    Err(format!(
        "替换配置文件失败（{}）：{}",
        path.display(),
        last_err.map(|e| e.to_string()).unwrap_or_default()
    ))
}
