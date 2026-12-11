use serde::Serialize;
use std::path::{Path, PathBuf};

/// 便携目录约定：engine / models / data 一律与 DrawBench.exe 位于同一目录，
/// 整个文件夹拷贝即可迁移，删掉 data\ 即恢复出厂。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppPaths {
    pub app_dir: PathBuf,
    pub engine_dir: PathBuf,
    pub models_dir: PathBuf,
    pub data_dir: PathBuf,
    pub settings_path: PathBuf,
    pub tagger_csv_path: PathBuf,
    pub log_path: PathBuf,
}

impl AppPaths {
    pub fn detect() -> Self {
        Self::from_root(resolve_app_dir())
    }

    pub fn from_root(app_dir: PathBuf) -> Self {
        let engine_dir = app_dir.join("engine");
        let models_dir = app_dir.join("models");
        let data_dir = app_dir.join("data");
        let settings_path = data_dir.join("settings.json");
        let tagger_csv_path = data_dir.join("results.csv");
        let log_path = data_dir.join("app.log");

        Self {
            app_dir,
            engine_dir,
            models_dir,
            data_dir,
            settings_path,
            tagger_csv_path,
            log_path,
        }
    }

    /// 启动时建好所有便携目录，单项失败不中断启动。
    pub fn ensure_created(&self) {
        for dir in [&self.engine_dir, &self.models_dir, &self.data_dir] {
            let _ = std::fs::create_dir_all(dir);
        }
    }
}

fn resolve_app_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

/// 在系统文件管理器中打开目录（不存在则先创建）。
pub fn open_dir_in_explorer(dir: &Path) -> Result<(), String> {
    let raw = dir.to_string_lossy();
    if raw.trim().is_empty() {
        return Err("目录路径为空。".into());
    }

    if let Err(e) = std::fs::create_dir_all(dir) {
        return Err(format!("创建目录失败（{}）：{}", dir.display(), e));
    }

    #[cfg(target_os = "windows")]
    {
        let normalized = raw.replace('/', "\\");
        let clean = if let Some(unc) = normalized.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{unc}")
        } else if let Some(verbatim) = normalized.strip_prefix(r"\\?\") {
            verbatim.to_string()
        } else {
            normalized
        };
        std::process::Command::new("explorer")
            .arg(clean)
            .spawn()
            .map_err(|e| format!("打开资源管理器失败：{e}"))?;
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(dir)
            .spawn()
            .map_err(|e| format!("打开 Finder 失败：{e}"))?;
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(dir)
            .spawn()
            .map_err(|e| format!("打开文件管理器失败：{e}"))?;
    }

    Ok(())
}
