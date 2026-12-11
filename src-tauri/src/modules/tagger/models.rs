use serde::{Deserialize, Serialize};

fn default_threshold() -> f64 {
    0.35
}
fn default_char_threshold() -> f64 {
    0.85
}
fn default_true() -> bool {
    true
}
fn default_threads() -> usize {
    let cpus = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    (cpus / 2).clamp(1, 8)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaggerOptions {
    #[serde(default = "default_threshold")]
    pub threshold: f64,
    #[serde(default = "default_char_threshold")]
    pub character_threshold: f64,
    #[serde(default = "default_true")]
    pub output_rating: bool,
    #[serde(default = "default_true")]
    pub replace_underscore: bool,
    #[serde(default)]
    pub trailing_comma: bool,
    #[serde(default)]
    pub sort_by_score: bool,
    #[serde(default = "default_true")]
    pub escape_parens: bool,
}

impl Default for TaggerOptions {
    fn default() -> Self {
        Self {
            threshold: 0.35,
            character_threshold: 0.85,
            output_rating: true,
            replace_underscore: true,
            trailing_comma: false,
            sort_by_score: false,
            escape_parens: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaggerSettings {
    #[serde(default)]
    pub model_name: Option<String>,
    #[serde(default)]
    pub last_source_dir: Option<String>,
    #[serde(default = "default_threshold")]
    pub threshold: f64,
    #[serde(default = "default_char_threshold")]
    pub character_threshold: f64,
    #[serde(default = "default_true")]
    pub output_rating: bool,
    #[serde(default = "default_true")]
    pub replace_underscore: bool,
    #[serde(default)]
    pub trailing_comma: bool,
    #[serde(default)]
    pub sort_by_score: bool,
    #[serde(default = "default_true")]
    pub escape_parens: bool,
    #[serde(default = "default_threads")]
    pub threads: usize,
    #[serde(default = "default_true")]
    pub recursive: bool,
}

impl Default for TaggerSettings {
    fn default() -> Self {
        Self {
            model_name: None,
            last_source_dir: None,
            threshold: 0.35,
            character_threshold: 0.85,
            output_rating: true,
            replace_underscore: true,
            trailing_comma: false,
            sort_by_score: false,
            escape_parens: true,
            threads: default_threads(),
            recursive: true,
        }
    }
}

impl TaggerSettings {
    pub fn to_options(&self) -> TaggerOptions {
        TaggerOptions {
            threshold: self.threshold,
            character_threshold: self.character_threshold,
            output_rating: self.output_rating,
            replace_underscore: self.replace_underscore,
            trailing_comma: self.trailing_comma,
            sort_by_score: self.sort_by_score,
            escape_parens: self.escape_parens,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub name: String,
    pub onnx_path: String,
    pub csv_path: String,
    pub onnx_size: u64,
    pub display_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TagCategory {
    General,
    Character,
    Rating,
}

#[derive(Debug, Clone)]
pub struct TagEntry {
    pub name: String,
    pub category: i32,
    pub _count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagHit {
    pub name: String,
    pub score: f32,
    pub category: TagCategory,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagResult {
    pub text: String,
    pub copy_text: String,
    pub tags: Vec<TagHit>,
    pub rating: String,
    pub rating_score: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedRecord {
    pub file_name: String,
    pub directory: String,
    pub full_path: String,
    pub tag_count: usize,
    pub rating: String,
    pub rating_score: String,
    pub tags: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaggerItemUpdate {
    pub path: String,
    pub state: String, // "running" | "done" | "failed"
    pub tag_count: usize,
    pub tags: String,
    pub copy_text: String,
    pub rating: String,
    pub rating_score: f32,
    pub elapsed_ms: u64,
    pub error: Option<String>,
    pub done_count: usize,
    pub total_count: usize,
}
