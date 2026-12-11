use serde::{Deserialize, Serialize};

fn default_tile() -> u32 {
    500
}
fn default_rows() -> usize {
    3
}
fn default_gap() -> u32 {
    8
}
fn default_quality() -> u8 {
    92
}
fn default_out() -> String {
    "_output".into()
}
fn default_prefix() -> String {
    "sheet".into()
}
fn default_true() -> bool {
    true
}

/// 兼容原版 settings.json 的 "collage" 段。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollageSettings {
    #[serde(default)]
    pub flat_layout: bool,
    #[serde(default)]
    pub last_directory: String,
    #[serde(default = "default_tile")]
    pub tile_size: u32,
    #[serde(default = "default_rows")]
    pub rows: usize,
    #[serde(default = "default_gap")]
    pub gap: u32,
    #[serde(default = "default_quality")]
    pub quality: u8,
    /// 0 = contain, 1 = cover
    #[serde(default)]
    pub fit_mode: u8,
    /// 0 = png, 1 = jpg, 2 = webp
    #[serde(default)]
    pub format: u8,
    /// 0 = full, 1 = stem
    #[serde(default)]
    pub match_mode: u8,
    #[serde(default = "default_out")]
    pub output_folder: String,
    #[serde(default = "default_prefix")]
    pub prefix: String,
    #[serde(default = "default_true")]
    pub show_header: bool,
    #[serde(default = "default_true")]
    pub show_labels: bool,
    #[serde(default)]
    pub only_common: bool,
    #[serde(default = "default_true")]
    pub skip_single: bool,
    #[serde(default)]
    pub clean: bool,
    #[serde(default = "default_true")]
    pub open_after: bool,
}

impl Default for CollageSettings {
    fn default() -> Self {
        Self {
            flat_layout: false,
            last_directory: String::new(),
            tile_size: 500,
            rows: 3,
            gap: 8,
            quality: 92,
            fit_mode: 0,
            format: 0,
            match_mode: 0,
            output_folder: "_output".into(),
            prefix: "sheet".into(),
            show_header: true,
            show_labels: true,
            only_common: false,
            skip_single: true,
            clean: false,
            open_after: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollageRunRequest {
    pub base_dir: String,
    pub flat: bool,
    pub selected_models: Vec<String>,
    pub tile: u32,
    pub rows: usize,
    pub gap: u32,
    pub fit: String,    // "contain" | "cover"
    pub format: String, // "png" | "jpg" | "webp"
    pub quality: u8,
    pub match_mode: String, // "full" | "stem"
    pub only_common: bool,
    pub keep_single: bool,
    pub show_header: bool,
    pub show_labels: bool,
    pub out_dir: String,
    pub prefix: String,
    pub clean: bool,
    pub dry_run: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollageProgress {
    pub current: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollageSummary {
    pub sheets: usize,
    pub models: Vec<String>,
    pub layout: String,
    pub rows: usize,
    pub flat: bool,
    pub images: Option<usize>,
    pub missing: usize,
    pub errors: usize,
    pub output_dir: String,
    pub format: String,
    pub dry_run: bool,
}
