use super::models::{LoraConfigItem, WorkflowApiConfig, WorkflowLoaderMode};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

const POSITIVE_PLACEHOLDER: &str = "Positive Prompt";
const NEGATIVE_PLACEHOLDER: &str = "Negative Prompt";

#[derive(Debug, Clone)]
pub struct Img2ImgInput {
    pub uploaded_path: String,
    pub output_width: u32,
    pub output_height: u32,
    pub needs_crop: bool,
    pub denoise: f64,
}

/// 将可视化工作流配置编译为可直接提交给 ComfyUI `/prompt` 的 API JSON。
pub fn build_workflow_json(
    config: &WorkflowApiConfig,
    lora_trigger_words: &HashMap<String, String>,
    queue_positive_prompt: &str,
    override_negative_prompt: &str,
    date_suffix: &str,
    seed: i64,
    img2img: Option<&Img2ImgInput>,
) -> Value {
    let mut root = Map::new();
    let mut next_id = 1usize;
    let mut alloc_id = || -> String {
        let id = next_id.to_string();
        next_id += 1;
        id
    };

    let (mut model_ref, mut clip_ref, vae_ref) = match config.loader_mode {
        WorkflowLoaderMode::Checkpoint => {
            let ckpt_id = alloc_id();
            root.insert(
                ckpt_id.clone(),
                json!({
                    "class_type": "CheckpointLoaderSimple",
                    "inputs": { "ckpt_name": config.checkpoint_name.trim() },
                    "_meta": { "title": "Checkpoint加载器（简易）" }
                }),
            );
            (json!([ckpt_id, 0]), json!([ckpt_id, 1]), json!([ckpt_id, 2]))
        }
        WorkflowLoaderMode::UnetSplit => {
            let unet_id = alloc_id();
            let weight_dtype = if config.weight_dtype.trim().is_empty() {
                "default"
            } else {
                config.weight_dtype.trim()
            };
            root.insert(
                unet_id.clone(),
                json!({
                    "class_type": "UNETLoader",
                    "inputs": {
                        "unet_name": config.unet_name.trim(),
                        "weight_dtype": weight_dtype
                    },
                    "_meta": { "title": "UNet加载器" }
                }),
            );

            let clip_id = alloc_id();
            let clip_type = if config.clip_type.trim().is_empty() {
                "stable_diffusion"
            } else {
                config.clip_type.trim()
            };
            let clip_device = if config.clip_device.trim().is_empty() {
                "default"
            } else {
                config.clip_device.trim()
            };
            root.insert(
                clip_id.clone(),
                json!({
                    "class_type": "CLIPLoader",
                    "inputs": {
                        "clip_name": config.clip_name.trim(),
                        "type": clip_type,
                        "device": clip_device
                    },
                    "_meta": { "title": "加载CLIP" }
                }),
            );

            let vae_id = alloc_id();
            root.insert(
                vae_id.clone(),
                json!({
                    "class_type": "VAELoader",
                    "inputs": { "vae_name": config.vae_name.trim() },
                    "_meta": { "title": "加载VAE" }
                }),
            );

            (json!([unet_id, 0]), json!([clip_id, 0]), json!([vae_id, 0]))
        }
    };

    // 串联启用的 LoRA 并收集全局触发词
    let mut trigger_parts = Vec::new();
    for lora in config
        .loras
        .iter()
        .filter(|l| l.enabled && !l.lora_name.trim().is_empty())
    {
        let lora_name = lora.lora_name.trim();
        let lora_id = alloc_id();
        match config.loader_mode {
            WorkflowLoaderMode::Checkpoint => {
                root.insert(
                    lora_id.clone(),
                    json!({
                        "class_type": "LoraLoader",
                        "inputs": {
                            "lora_name": lora_name,
                            "strength_model": lora.strength_model,
                            "strength_clip": lora.strength_clip,
                            "model": model_ref,
                            "clip": clip_ref
                        },
                        "_meta": { "title": "加载LoRA" }
                    }),
                );
                model_ref = json!([lora_id, 0]);
                clip_ref = json!([lora_id, 1]);
            }
            WorkflowLoaderMode::UnetSplit => {
                root.insert(
                    lora_id.clone(),
                    json!({
                        "class_type": "LoraLoaderModelOnly",
                        "inputs": {
                            "lora_name": lora_name,
                            "strength_model": lora.strength_model,
                            "model": model_ref
                        },
                        "_meta": { "title": "LoRA加载器（仅模型）" }
                    }),
                );
                model_ref = json!([lora_id, 0]);
            }
        }

        if let Some(raw_trigger) = lora_trigger_words.get(&lora_name.to_ascii_lowercase()) {
            let cleaned = clean_prompt_fragment(raw_trigger);
            if !cleaned.is_empty() {
                trigger_parts.push(cleaned);
            }
        }
    }

    let cleaned_queue = clean_prompt_fragment(queue_positive_prompt);
    let combined_queue = if trigger_parts.is_empty() {
        cleaned_queue
    } else {
        join_prompt_parts(&trigger_parts.join(", "), &cleaned_queue)
    };
    let final_positive = merge_prompt(&config.positive_template, &combined_queue, POSITIVE_PLACEHOLDER);

    let final_negative = merge_prompt(
        &config.negative_template,
        &clean_prompt_fragment(override_negative_prompt),
        NEGATIVE_PLACEHOLDER,
    );

    let pos_id = alloc_id();
    root.insert(
        pos_id.clone(),
        json!({
            "class_type": "CLIPTextEncode",
            "inputs": {
                "text": final_positive,
                "clip": clip_ref.clone()
            },
            "_meta": { "title": "Positive Prompt" }
        }),
    );

    let neg_id = alloc_id();
    root.insert(
        neg_id.clone(),
        json!({
            "class_type": "CLIPTextEncode",
            "inputs": {
                "text": final_negative,
                "clip": clip_ref
            },
            "_meta": { "title": "Negative Prompt" }
        }),
    );

    let latent_id = if let Some(i2i) = img2img {
        let load_id = alloc_id();
        root.insert(
            load_id.clone(),
            json!({
                "class_type": "LoadImage",
                "inputs": { "image": i2i.uploaded_path },
                "_meta": { "title": "加载原图" }
            }),
        );
        let encode_id = alloc_id();
        root.insert(
            encode_id.clone(),
            json!({
                "class_type": "VAEEncode",
                "inputs": {
                    "pixels": [load_id, 0],
                    "vae": vae_ref.clone()
                },
                "_meta": { "title": "原图编码" }
            }),
        );
        let repeat_id = alloc_id();
        root.insert(
            repeat_id.clone(),
            json!({
                "class_type": "RepeatLatentBatch",
                "inputs": {
                    "samples": [encode_id, 0],
                    "amount": config.batch_size.max(1)
                },
                "_meta": { "title": "复制Latent批次" }
            }),
        );
        repeat_id
    } else {
        let lid = alloc_id();
        root.insert(
            lid.clone(),
            json!({
                "class_type": "EmptyLatentImage",
                "inputs": {
                    "width": config.width.max(64),
                    "height": config.height.max(64),
                    "batch_size": config.batch_size.max(1)
                },
                "_meta": { "title": "空Latent图像" }
            }),
        );
        lid
    };

    let sampler_id = alloc_id();
    let sampler_name = if config.sampler_name.trim().is_empty() {
        "euler_ancestral"
    } else {
        config.sampler_name.trim()
    };
    let scheduler = if config.scheduler.trim().is_empty() {
        "normal"
    } else {
        config.scheduler.trim()
    };
    let denoise = img2img.map(|i| i.denoise).unwrap_or(config.denoise);

    root.insert(
        sampler_id.clone(),
        json!({
            "class_type": "KSampler",
            "inputs": {
                "seed": seed,
                "steps": config.steps.max(1),
                "cfg": config.cfg,
                "sampler_name": sampler_name,
                "scheduler": scheduler,
                "denoise": denoise,
                "model": model_ref,
                "positive": [pos_id, 0],
                "negative": [neg_id, 0],
                "latent_image": [latent_id, 0]
            },
            "_meta": { "title": "K采样器" }
        }),
    );

    let decode_id = alloc_id();
    root.insert(
        decode_id.clone(),
        json!({
            "class_type": "VAEDecode",
            "inputs": {
                "samples": [sampler_id, 0],
                "vae": vae_ref
            },
            "_meta": { "title": "VAE解码" }
        }),
    );

    let save_img_ref = if let Some(i2i) = img2img.filter(|i| i.needs_crop) {
        let crop_id = alloc_id();
        root.insert(
            crop_id.clone(),
            json!({
                "class_type": "ImageCrop",
                "inputs": {
                    "image": [decode_id, 0],
                    "width": i2i.output_width,
                    "height": i2i.output_height,
                    "x": 0,
                    "y": 0
                },
                "_meta": { "title": "裁除对齐补边" }
            }),
        );
        crop_id
    } else {
        decode_id
    };

    let mut prefix = if config.filename_prefix.trim().is_empty() {
        format!("{}/", sanitize_prefix(&config.name))
    } else {
        config.filename_prefix.trim().to_string()
    };
    if !date_suffix.trim().is_empty() && !prefix.ends_with(date_suffix) {
        prefix.push_str(date_suffix);
    }

    let save_id = alloc_id();
    root.insert(
        save_id,
        json!({
            "class_type": "SaveImage",
            "inputs": {
                "filename_prefix": prefix,
                "images": [save_img_ref, 0]
            },
            "_meta": { "title": "保存图像" }
        }),
    );

    Value::Object(root)
}

pub fn validate_workflow(config: &WorkflowApiConfig) -> Result<(), String> {
    if config.name.trim().is_empty() {
        return Err("工作流名称不能为空。".into());
    }
    match config.loader_mode {
        WorkflowLoaderMode::Checkpoint => {
            if config.checkpoint_name.trim().is_empty() {
                return Err(format!("[{}] 未选择 Checkpoint 模型。", config.name));
            }
        }
        WorkflowLoaderMode::UnetSplit => {
            if config.unet_name.trim().is_empty() {
                return Err(format!("[{}] 未选择 UNet 模型。", config.name));
            }
            if config.clip_name.trim().is_empty() {
                return Err(format!("[{}] 未选择 CLIP 模型。", config.name));
            }
            if config.vae_name.trim().is_empty() {
                return Err(format!("[{}] 未选择 VAE 模型。", config.name));
            }
        }
    }
    Ok(())
}

pub fn import_from_json_file(path: &Path) -> Result<WorkflowApiConfig, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("读取 JSON 文件失败：{e}"))?;
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("导入工作流");
    import_from_json(&text, name)
}

pub fn import_from_json(json_text: &str, default_name: &str) -> Result<WorkflowApiConfig, String> {
    let Value::Object(root) = serde_json::from_str::<Value>(json_text)
        .map_err(|e| format!("不是有效的 JSON 对象：{e}"))?
    else {
        return Err("不是有效的 JSON 对象".into());
    };

    let safe_name = if default_name.trim().is_empty() {
        "导入工作流"
    } else {
        default_name.trim()
    };

    let mut cfg = WorkflowApiConfig {
        name: safe_name.to_string(),
        filename_prefix: format!("{}/", sanitize_prefix(safe_name)),
        ..Default::default()
    };

    let find_by_class = |cls: &str| -> Option<&Map<String, Value>> {
        root.values().filter_map(|v| v.as_object()).find(|n| {
            n.get("class_type")
                .and_then(|c| c.as_str())
                .map(|c| c.eq_ignore_ascii_case(cls))
                .unwrap_or(false)
        })
    };

    if let Some(unet) = find_by_class("UNETLoader") {
        cfg.loader_mode = WorkflowLoaderMode::UnetSplit;
        cfg.unet_name = read_str(unet, "unet_name", "");
        cfg.weight_dtype = read_str(unet, "weight_dtype", "default");
        if let Some(clip) = find_by_class("CLIPLoader") {
            cfg.clip_name = read_str(clip, "clip_name", "");
            cfg.clip_type = read_str(clip, "type", "stable_diffusion");
            cfg.clip_device = read_str(clip, "device", "default");
        }
        if let Some(vae) = find_by_class("VAELoader") {
            cfg.vae_name = read_str(vae, "vae_name", "");
        }
    } else if let Some(ckpt) = find_by_class("CheckpointLoaderSimple") {
        cfg.loader_mode = WorkflowLoaderMode::Checkpoint;
        cfg.checkpoint_name = read_str(ckpt, "ckpt_name", "");
    } else {
        return Err("未找到 CheckpointLoaderSimple 或 UNETLoader 节点".into());
    }

    if let Some(sampler) = find_by_class("KSampler").or_else(|| find_by_class("KSamplerAdvanced")) {
        cfg.steps = read_i32(sampler, "steps", 20);
        cfg.cfg = read_f64(sampler, "cfg", 5.0);
        cfg.sampler_name = read_str(sampler, "sampler_name", "euler_ancestral");
        cfg.scheduler = read_str(sampler, "scheduler", "normal");
        cfg.denoise = read_f64(sampler, "denoise", 1.0);

        // 优先从 KSampler 的 positive / negative 连线解析正负提示词节点（兼容标准 ComfyUI 导出）
        if let Some(pos_id) = read_link_id(sampler.get("inputs").and_then(|i| i.get("positive"))) {
            if let Some(node) = root.get(&pos_id).and_then(|v| v.as_object()) {
                let text = clean_prompt_fragment(&read_str(node, "text", ""));
                if !text.is_empty() {
                    cfg.positive_template = text;
                }
            }
        }
        if let Some(neg_id) = read_link_id(sampler.get("inputs").and_then(|i| i.get("negative"))) {
            if let Some(node) = root.get(&neg_id).and_then(|v| v.as_object()) {
                let text = clean_prompt_fragment(&read_str(node, "text", ""));
                if !text.is_empty() {
                    cfg.negative_template = text;
                }
            }
        }

        let mut lora_chain = Vec::new();
        let mut visited = HashSet::new();
        let mut cur = read_link_id(sampler.get("inputs").and_then(|i| i.get("model")));
        while let Some(id) = cur {
            if !visited.insert(id.clone()) {
                break;
            }
            let Some(node) = root.get(&id).and_then(|v| v.as_object()) else {
                break;
            };
            let ct = node.get("class_type").and_then(|v| v.as_str()).unwrap_or("");
            if ct == "LoraLoader" || ct == "LoraLoaderModelOnly" {
                lora_chain.push(LoraConfigItem {
                    enabled: true,
                    lora_name: read_str(node, "lora_name", ""),
                    strength_model: read_f64(node, "strength_model", 1.0),
                    strength_clip: if ct == "LoraLoader" {
                        read_f64(node, "strength_clip", 1.0)
                    } else {
                        1.0
                    },
                });
            }
            cur = read_link_id(node.get("inputs").and_then(|i| i.get("model")));
        }
        lora_chain.reverse();
        cfg.loras = lora_chain;
    }

    if let Some(latent) = find_by_class("EmptyLatentImage") {
        cfg.width = read_i32(latent, "width", 1024);
        cfg.height = read_i32(latent, "height", 1024);
        cfg.batch_size = read_i32(latent, "batch_size", 1);
    }

    if let Some(save) = find_by_class("SaveImage") {
        let p = read_str(save, "filename_prefix", "");
        if !p.is_empty() {
            cfg.filename_prefix = p;
        }
    }

    for v in root.values() {
        let Some(node) = v.as_object() else { continue };
        let is_clip = node
            .get("class_type")
            .and_then(|c| c.as_str())
            .map(|c| c.eq_ignore_ascii_case("CLIPTextEncode"))
            .unwrap_or(false);
        if !is_clip {
            continue;
        }
        let title = node
            .get("_meta")
            .and_then(|m| m.get("title"))
            .and_then(|t| t.as_str())
            .unwrap_or("");
        let text = clean_prompt_fragment(&read_str(node, "text", ""));
        let lower = title.to_ascii_lowercase();
        if lower.contains("positive") && cfg.positive_template.is_empty() {
            cfg.positive_template = text;
        } else if lower.contains("negative") && cfg.negative_template.is_empty() {
            cfg.negative_template = text;
        }
    }

    Ok(cfg)
}

fn merge_prompt(template: &str, incoming: &str, placeholder: &str) -> String {
    let clean_tpl = clean_prompt_fragment(template);
    let clean_in = clean_prompt_fragment(incoming);
    if clean_tpl.is_empty() {
        return clean_in;
    }

    let tpl_lower = clean_tpl.to_ascii_lowercase();
    let ph_lower = placeholder.to_ascii_lowercase();
    if !tpl_lower.contains(&ph_lower) {
        return if clean_in.is_empty() {
            clean_tpl
        } else {
            join_prompt_parts(&clean_tpl, &clean_in)
        };
    }

    let mut out = String::with_capacity(clean_tpl.len() + clean_in.len());
    let mut start = 0usize;
    while let Some(rel) = tpl_lower[start..].find(&ph_lower) {
        let idx = start + rel;
        out.push_str(&clean_tpl[start..idx]);
        out.push_str(&clean_in);
        start = idx + placeholder.len();
    }
    out.push_str(&clean_tpl[start..]);
    // 清理占位符被替空后可能残留的连续逗号
    let normalized = out
        .split(',')
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    clean_prompt_fragment(&normalized)
}

fn clean_prompt_fragment(text: &str) -> String {
    let s = text.replace('\u{200B}', "").replace('\u{FEFF}', "");
    s.trim()
        .trim_matches(|c| c == ',' || c == '，')
        .trim()
        .to_string()
}

fn join_prompt_parts(first: &str, second: &str) -> String {
    if first.trim().is_empty() {
        return second.to_string();
    }
    if second.trim().is_empty() {
        return first.to_string();
    }
    format!("{first}, {second}")
}

fn sanitize_prefix(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let t = cleaned.trim();
    if t.is_empty() {
        "output".into()
    } else {
        t.to_string()
    }
}

fn read_str(node: &Map<String, Value>, key: &str, fallback: &str) -> String {
    node.get("inputs")
        .and_then(|i| i.get(key))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| fallback.to_string())
}

fn read_i32(node: &Map<String, Value>, key: &str, fallback: i32) -> i32 {
    node.get("inputs")
        .and_then(|i| i.get(key))
        .and_then(|v| v.as_i64().map(|x| x as i32).or_else(|| v.as_f64().map(|f| f as i32)))
        .unwrap_or(fallback)
}

fn read_f64(node: &Map<String, Value>, key: &str, fallback: f64) -> f64 {
    node.get("inputs")
        .and_then(|i| i.get(key))
        .and_then(|v| v.as_f64())
        .unwrap_or(fallback)
}

fn read_link_id(val: Option<&Value>) -> Option<String> {
    let arr = val?.as_array()?;
    let first = arr.first()?;
    first
        .as_str()
        .map(|s| s.to_string())
        .or_else(|| first.as_i64().map(|n| n.to_string()))
}
