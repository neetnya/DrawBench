use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerationParameters {
    pub source: String,
    pub positive_prompt: String,
    pub negative_prompt: String,
    pub model: Option<String>,
    pub model_hash: Option<String>,
    pub vae: Option<String>,
    pub sampler: Option<String>,
    pub scheduler: Option<String>,
    pub steps: Option<i32>,
    pub cfg_scale: Option<f64>,
    pub seed: Option<i64>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub clip_skip: Option<String>,
    pub denoise: Option<f64>,
    pub extra: BTreeMap<String, String>,
    pub raw_text: String,
    pub prompt_json: Option<String>,
    pub workflow_json: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageTagInfo {
    pub file_path: String,
    pub file_name: String,
    pub file_size: u64,
    #[serde(default)]
    pub is_directory: bool,
    pub pixel_width: Option<u32>,
    pub pixel_height: Option<u32>,
    pub parameters: GenerationParameters,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositiveTxtExportItem {
    pub file_path: String,
    pub positive_prompt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositiveTxtExportSummary {
    pub saved: usize,
    pub skipped_empty: usize,
    pub skipped_existing: usize,
    pub failed: usize,
    pub errors: Vec<String>,
}
