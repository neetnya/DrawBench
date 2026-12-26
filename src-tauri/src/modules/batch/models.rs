use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkflowLoaderMode {
    #[default]
    Checkpoint,
    UnetSplit,
}

fn default_one_f64() -> f64 {
    1.0
}
fn default_true() -> bool {
    true
}
fn default_wf_id() -> String {
    Uuid::new_v4().simple().to_string()
}
fn default_wf_name() -> String {
    "新工作流".into()
}
fn default_prefix() -> String {
    "output/".into()
}
fn default_str_default() -> String {
    "default".into()
}
fn default_clip_type() -> String {
    "stable_diffusion".into()
}
fn default_dim() -> i32 {
    1024
}
fn default_steps() -> i32 {
    20
}
fn default_cfg() -> f64 {
    5.0
}
fn default_sampler() -> String {
    "euler_ancestral".into()
}
fn default_scheduler() -> String {
    "karras".into()
}
fn default_pos() -> String {
    "masterpiece, best quality".into()
}
fn default_neg() -> String {
    "bad quality, worst quality".into()
}
fn default_comfy_url() -> String {
    "http://127.0.0.1:8188".into()
}
fn default_img2img_pixels() -> i64 {
    1536 * 1536
}
fn default_img2img_edge() -> i32 {
    2048
}
fn default_img2img_denoise() -> f64 {
    0.45
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoraProfile {
    #[serde(default)]
    pub lora_name: String,
    #[serde(default)]
    pub alias: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub trigger_words: String,
    #[serde(default = "default_one_f64")]
    pub default_strength_model: f64,
    #[serde(default = "default_one_f64")]
    pub default_strength_clip: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoraConfigItem {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub lora_name: String,
    #[serde(default = "default_one_f64")]
    pub strength_model: f64,
    #[serde(default = "default_one_f64")]
    pub strength_clip: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowApiConfig {
    #[serde(default = "default_wf_id")]
    pub id: String,
    #[serde(default = "default_wf_name")]
    pub name: String,
    #[serde(default = "default_prefix")]
    pub filename_prefix: String,
    #[serde(default)]
    pub loader_mode: WorkflowLoaderMode,

    #[serde(default)]
    pub checkpoint_name: String,

    #[serde(default)]
    pub unet_name: String,
    #[serde(default = "default_str_default")]
    pub weight_dtype: String,
    #[serde(default)]
    pub clip_name: String,
    #[serde(default = "default_clip_type")]
    pub clip_type: String,
    #[serde(default = "default_str_default")]
    pub clip_device: String,
    #[serde(default)]
    pub vae_name: String,

    #[serde(default = "default_dim")]
    pub width: i32,
    #[serde(default = "default_dim")]
    pub height: i32,
    #[serde(default = "default_steps")]
    pub steps: i32,
    #[serde(default = "default_cfg")]
    pub cfg: f64,
    #[serde(default = "default_sampler")]
    pub sampler_name: String,
    #[serde(default = "default_scheduler")]
    pub scheduler: String,
    #[serde(default = "default_one_f64")]
    pub denoise: f64,

    #[serde(default = "default_pos")]
    pub positive_template: String,
    #[serde(default = "default_neg")]
    pub negative_template: String,

    #[serde(default)]
    pub loras: Vec<LoraConfigItem>,
}

impl Default for WorkflowApiConfig {
    fn default() -> Self {
        Self {
            id: default_wf_id(),
            name: default_wf_name(),
            filename_prefix: default_prefix(),
            loader_mode: WorkflowLoaderMode::Checkpoint,
            checkpoint_name: String::new(),
            unet_name: String::new(),
            weight_dtype: default_str_default(),
            clip_name: String::new(),
            clip_type: default_clip_type(),
            clip_device: default_str_default(),
            vae_name: String::new(),
            width: 1024,
            height: 1024,
            steps: 20,
            cfg: 5.0,
            sampler_name: default_sampler(),
            scheduler: default_scheduler(),
            denoise: 1.0,
            positive_template: default_pos(),
            negative_template: default_neg(),
            loras: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchSettings {
    #[serde(default)]
    pub workflows: Vec<WorkflowApiConfig>,
    #[serde(default)]
    pub lora_profiles: Vec<LoraProfile>,
    #[serde(default)]
    pub lora_categories: Vec<String>,
    #[serde(default)]
    pub lora_trigger_words: HashMap<String, String>,
    #[serde(default)]
    pub enabled_workflows: Vec<String>,
    #[serde(default)]
    pub has_saved_selection: bool,
    #[serde(default = "default_comfy_url")]
    pub comfy_base_url: String,
    #[serde(default = "default_img2img_pixels")]
    pub img2img_max_pixels: i64,
    #[serde(default = "default_img2img_edge")]
    pub img2img_max_long_edge: i32,
    #[serde(default = "default_img2img_denoise")]
    pub img2img_denoise: f64,
}

impl Default for BatchSettings {
    fn default() -> Self {
        Self {
            workflows: Vec::new(),
            lora_profiles: Vec::new(),
            lora_categories: Vec::new(),
            lora_trigger_words: HashMap::new(),
            enabled_workflows: Vec::new(),
            has_saved_selection: false,
            comfy_base_url: default_comfy_url(),
            img2img_max_pixels: default_img2img_pixels(),
            img2img_max_long_edge: default_img2img_edge(),
            img2img_denoise: default_img2img_denoise(),
        }
    }
}

impl BatchSettings {
    pub fn default_lora_strength(lora_name: &str) -> f64 {
        if lora_name.to_ascii_lowercase().contains("illustrious") {
            0.8
        } else {
            1.0
        }
    }

    pub fn normalize(&mut self) {
        if self.img2img_max_pixels <= 0 {
            self.img2img_max_pixels = 1536 * 1536;
        } else {
            self.img2img_max_pixels = self.img2img_max_pixels.clamp(65536, 64_000_000);
        }
        if self.img2img_max_long_edge <= 0 {
            self.img2img_max_long_edge = 2048;
        } else {
            self.img2img_max_long_edge = self.img2img_max_long_edge.clamp(64, 16_384);
        }
        if self.img2img_denoise.is_nan() {
            self.img2img_denoise = 0.45;
        } else {
            self.img2img_denoise = self.img2img_denoise.clamp(0.0, 1.0);
        }

        // 合并旧版 loraTriggerWords -> loraProfiles
        let legacy: Vec<(String, String)> = self
            .lora_trigger_words
            .iter()
            .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
            .filter(|(k, _)| !k.is_empty())
            .collect();

        for (key, trigger) in legacy {
            if let Some(existing) = self
                .lora_profiles
                .iter_mut()
                .find(|p| p.lora_name.trim().eq_ignore_ascii_case(&key))
            {
                if existing.trigger_words.trim().is_empty() && !trigger.is_empty() {
                    existing.trigger_words = trigger;
                }
            } else {
                let s = Self::default_lora_strength(&key);
                self.lora_profiles.push(LoraProfile {
                    lora_name: key,
                    alias: String::new(),
                    category: String::new(),
                    trigger_words: trigger,
                    default_strength_model: s,
                    default_strength_clip: s,
                });
            }
        }
        // 迁移后清空旧字段，防止已删除的 LoRA 或已清空的触发词在下次保存时复活
        self.lora_trigger_words.clear();

        // 确保工作流里引用的 LoRA 也在全局库里可见
        let wf_loras: Vec<(String, f64, f64)> = self
            .workflows
            .iter()
            .flat_map(|w| w.loras.iter())
            .filter(|l| !l.lora_name.trim().is_empty())
            .map(|l| (l.lora_name.trim().to_string(), l.strength_model, l.strength_clip))
            .collect();

        for (name, sm, sc) in wf_loras {
            let exists = self
                .lora_profiles
                .iter()
                .any(|p| p.lora_name.trim().eq_ignore_ascii_case(&name));
            if !exists {
                self.lora_profiles.push(LoraProfile {
                    lora_name: name,
                    alias: String::new(),
                    category: String::new(),
                    trigger_words: String::new(),
                    default_strength_model: sm,
                    default_strength_clip: sc,
                });
            }
        }

        // 去重分类列表
        let mut seen_cat = HashSet::new();
        let mut cats = Vec::new();
        for c in self
            .lora_categories
            .iter()
            .chain(self.lora_profiles.iter().map(|p| &p.category))
        {
            let t = c.trim();
            if !t.is_empty() && seen_cat.insert(t.to_ascii_lowercase()) {
                cats.push(t.to_string());
            }
        }
        self.lora_categories = cats;
    }

    pub fn build_trigger_lookup(&self) -> HashMap<String, String> {
        let mut map = HashMap::new();
        for p in &self.lora_profiles {
            let k = p.lora_name.trim().to_ascii_lowercase();
            let t = p.trigger_words.trim();
            if !k.is_empty() && !t.is_empty() {
                map.insert(k, t.to_string());
            }
        }
        map
    }
}

/// 按架构过滤 LoRA 列表（Checkpoint 优先 illustrious，UNet 分离优先 anima）。
pub fn filter_loras_by_architecture(paths: &[String], mode: WorkflowLoaderMode) -> Vec<String> {
    let (preferred, excluded) = match mode {
        WorkflowLoaderMode::Checkpoint => ("illustrious", "anima"),
        WorkflowLoaderMode::UnetSplit => ("anima", "illustrious"),
    };
    let candidates: Vec<String> = paths
        .iter()
        .filter(|p| !p.to_ascii_lowercase().contains(excluded))
        .cloned()
        .collect();
    let matches: Vec<String> = candidates
        .iter()
        .filter(|p| p.to_ascii_lowercase().contains(preferred))
        .cloned()
        .collect();
    if !matches.is_empty() {
        matches
    } else {
        candidates
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_clamps_img2img_limits_and_dedupes_categories() {
        let mut s = BatchSettings {
            img2img_max_pixels: i64::MAX,
            img2img_max_long_edge: 999_999,
            img2img_denoise: f64::NAN,
            lora_categories: vec!["Style".into(), "style".into(), "".into()],
            ..Default::default()
        };
        s.normalize();
        assert_eq!(s.img2img_max_pixels, 64_000_000);
        assert_eq!(s.img2img_max_long_edge, 16_384);
        assert!((s.img2img_denoise - 0.45).abs() < 1e-9);
        assert_eq!(s.lora_categories, vec!["Style"]);
    }
}
