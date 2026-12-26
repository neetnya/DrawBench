use crate::core::comfy::ComfyClient;
use reqwest::Client;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;
use std::time::Duration;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComfyOptionsCatalog {
    pub checkpoints: Vec<String>,
    pub unets: Vec<String>,
    pub weight_dtypes: Vec<String>,
    pub clips: Vec<String>,
    pub clip_types: Vec<String>,
    pub vaes: Vec<String>,
    pub loras: Vec<String>,
    pub samplers: Vec<String>,
    pub schedulers: Vec<String>,
}

impl Default for ComfyOptionsCatalog {
    fn default() -> Self {
        Self {
            checkpoints: Vec::new(),
            unets: Vec::new(),
            weight_dtypes: vec![
                "default",
                "fp8_e4m3fn",
                "fp8_e4m3fn_fast",
                "fp8_e5m2",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            clips: Vec::new(),
            clip_types: vec![
                "stable_diffusion",
                "stable_cascade",
                "sd3",
                "stable_audio",
                "mochi",
                "ltxv",
                "pixart",
                "cosmos",
                "lumina2",
                "wan",
                "hidream",
                "chroma",
                "ace",
                "omnigen2",
                "qwen_image",
                "flux",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            vaes: Vec::new(),
            loras: Vec::new(),
            samplers: vec![
                "euler",
                "euler_ancestral",
                "heun",
                "dpm_2",
                "dpm_2_ancestral",
                "lms",
                "dpmpp_2s_ancestral",
                "dpmpp_sde",
                "dpmpp_2m",
                "dpmpp_2m_sde",
                "dpmpp_3m_sde",
                "er_sde",
                "uni_pc",
                "res_multistep",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            schedulers: vec![
                "normal",
                "karras",
                "exponential",
                "sgm_uniform",
                "simple",
                "ddim_uniform",
                "beta",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectInfoResponse {
    pub ok: bool,
    pub catalog: ComfyOptionsCatalog,
    pub message: String,
}

pub async fn fetch_catalog(base_url: &str) -> ObjectInfoResponse {
    let normalized = ComfyClient::normalize(base_url);
    let fallback = ComfyOptionsCatalog::default();
    let http = Client::builder()
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap_or_else(|_| Client::new());

    // 每个唯一节点类仅请求一次 /object_info（6 次代替 9 次）
    let (ckpt_doc, unet_doc, clip_doc, vae_doc, lora_doc, sampler_doc) = tokio::join!(
        fetch_node_json(&http, &normalized, "CheckpointLoaderSimple"),
        fetch_node_json(&http, &normalized, "UNETLoader"),
        fetch_node_json(&http, &normalized, "CLIPLoader"),
        fetch_node_json(&http, &normalized, "VAELoader"),
        fetch_node_json(&http, &normalized, "LoraLoader"),
        fetch_node_json(&http, &normalized, "KSampler"),
    );

    let checkpoints = extract_node_options(ckpt_doc.as_ref(), "CheckpointLoaderSimple", "ckpt_name");
    let unets = extract_node_options(unet_doc.as_ref(), "UNETLoader", "unet_name");
    let dtypes = extract_node_options(unet_doc.as_ref(), "UNETLoader", "weight_dtype");
    let clips = extract_node_options(clip_doc.as_ref(), "CLIPLoader", "clip_name");
    let clip_types = extract_node_options(clip_doc.as_ref(), "CLIPLoader", "type");
    let vaes = extract_node_options(vae_doc.as_ref(), "VAELoader", "vae_name");
    let loras = extract_node_options(lora_doc.as_ref(), "LoraLoader", "lora_name");
    let samplers = extract_node_options(sampler_doc.as_ref(), "KSampler", "sampler_name");
    let schedulers = extract_node_options(sampler_doc.as_ref(), "KSampler", "scheduler");

    let got_samplers = !samplers.is_empty();
    let catalog = ComfyOptionsCatalog {
        checkpoints,
        unets,
        weight_dtypes: if dtypes.is_empty() {
            fallback.weight_dtypes
        } else {
            dtypes
        },
        clips,
        clip_types: if clip_types.is_empty() {
            fallback.clip_types
        } else {
            clip_types
        },
        vaes,
        loras,
        samplers: if samplers.is_empty() {
            fallback.samplers
        } else {
            samplers
        },
        schedulers: if schedulers.is_empty() {
            fallback.schedulers
        } else {
            schedulers
        },
    };

    let total = catalog.checkpoints.len() + catalog.unets.len() + catalog.loras.len();
    if total == 0 && !got_samplers {
        return ObjectInfoResponse {
            ok: false,
            catalog,
            message: format!("未能从 {normalized} 读取模型列表，请确认 ComfyUI 已启动。"),
        };
    }

    let message = format!(
        "已同步：Checkpoint {} · UNet {} · LoRA {}",
        catalog.checkpoints.len(),
        catalog.unets.len(),
        catalog.loras.len()
    );
    ObjectInfoResponse {
        ok: true,
        catalog,
        message,
    }
}

pub async fn fetch_lora_options(base_url: &str, model_only: bool) -> Result<Vec<String>, String> {
    let normalized = ComfyClient::normalize(base_url);
    let http = Client::builder()
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap_or_else(|_| Client::new());
    let cls = if model_only {
        "LoraLoaderModelOnly"
    } else {
        "LoraLoader"
    };
    let doc = fetch_node_json(&http, &normalized, cls)
        .await
        .ok_or_else(|| format!("未能从 {normalized} 读取 LoRA 列表，请确认 ComfyUI 已启动。"))?;
    Ok(extract_node_options(Some(&doc), cls, "lora_name"))
}

async fn fetch_node_json(http: &Client, base_url: &str, node_class: &str) -> Option<Value> {
    let url = format!("{base_url}/object_info/{node_class}");
    let resp = http.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<Value>().await.ok()
}

fn extract_node_options(root: Option<&Value>, node_class: &str, input_field: &str) -> Vec<String> {
    let Some(root) = root else {
        return Vec::new();
    };
    let Some(field_spec) = root
        .get(node_class)
        .and_then(|n| n.get("input"))
        .and_then(|i| i.get("required"))
        .and_then(|r| r.get(input_field))
        .and_then(|f| f.as_array())
    else {
        return Vec::new();
    };

    let options_arr = field_spec.first().and_then(|v| v.as_array()).or_else(|| {
        field_spec
            .get(1)
            .and_then(|v| v.as_object())
            .and_then(|m| m.get("options"))
            .and_then(|o| o.as_array())
    });

    let Some(arr) = options_arr else {
        return Vec::new();
    };

    let mut seen = HashSet::new();
    let mut list: Vec<String> = arr
        .iter()
        .filter_map(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .filter(|s| seen.insert(s.to_ascii_lowercase()))
        .map(|s| s.to_string())
        .collect();
    list.sort_by_key(|a| a.to_ascii_lowercase());
    list
}
