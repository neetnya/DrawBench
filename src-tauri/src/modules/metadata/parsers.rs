use super::models::GenerationParameters;
use regex::Regex;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::OnceLock;

const MAX_RAW_CHARS: usize = 200_000;

pub fn parse_parameters(chunks: &BTreeMap<String, String>) -> GenerationParameters {
    let mut p = GenerationParameters {
        raw_text: build_raw_text(chunks),
        ..Default::default()
    };

    if chunks.is_empty() {
        p.source = "无元数据".into();
        return p;
    }

    // 1. Stable Diffusion WebUI / Forge —— parameters 块
    if let Some(parameters_text) = get_ci(chunks, "parameters") {
        if try_parse_webui(parameters_text, &mut p) {
            return finish(p);
        }
    }

    // 2. ComfyUI —— prompt 块
    if let Some(comfy_text) = get_ci(chunks, "prompt") {
        if try_parse_comfyui(comfy_text, &mut p) {
            p.prompt_json = Some(comfy_text.to_string());
            if let Some(wf) = get_ci(chunks, "workflow") {
                p.workflow_json = Some(wf.to_string());
            }
            return finish(p);
        }
    }

    // 3. NovelAI —— Comment(JSON) + Description
    if let Some(comment) = get_ci(chunks, "Comment") {
        let desc = get_ci(chunks, "Description");
        if try_parse_novelai(comment, &mut p, desc) {
            return finish(p);
        }
    }

    // 4. 各种包一层的写法：EXIF UserComment / XMP / 自定义 key
    for value in chunks.values() {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            continue;
        }

        if trimmed.contains("\"class_type\"") {
            let stripped = strip_json_prefix(trimmed);
            if try_parse_comfyui(stripped, &mut p) {
                p.prompt_json = Some(stripped.to_string());
                return finish(p);
            }
        }

        if trimmed.starts_with('{') && try_parse_novelai(trimmed, &mut p, None) {
            return finish(p);
        }

        if (value.contains("Negative prompt:") || value.contains("Steps:"))
            && try_parse_webui(value, &mut p)
        {
            return finish(p);
        }

        if trimmed.len() > 11
            && trimmed.as_bytes()[..11].eq_ignore_ascii_case(b"parameters:")
            && try_parse_webui(&trimmed[11..], &mut p)
        {
            return finish(p);
        }
    }

    // 5. 纯文本提示词兜底
    if let Some(desc) = get_ci(chunks, "Description") {
        if !desc.trim().is_empty() {
            p.source = "NovelAI".into();
            p.positive_prompt = desc.trim().to_string();
            return finish(p);
        }
    }

    for (k, v) in chunks {
        let val = v.trim();
        if val.len() < 8 || is_non_prompt_key(k) {
            continue;
        }
        p.positive_prompt = val.to_string();
        p.source = "未知格式（按原文显示）".into();
        return finish(p);
    }

    p.source = "有元数据但未识别".into();
    finish(p)
}

fn finish(mut p: GenerationParameters) -> GenerationParameters {
    if p.source.trim().is_empty() {
        p.source = "未知".into();
    }
    p
}

fn is_non_prompt_key(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "software"
            | "exif:software"
            | "exif:make"
            | "exif:model"
            | "exif:datetime"
            | "exif:artist"
            | "xmp"
            | "comment"
    )
}

fn get_ci<'a>(chunks: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    if let Some(v) = chunks.get(key) {
        if !v.trim().is_empty() {
            return Some(v.as_str());
        }
    }
    chunks
        .iter()
        .find(|(k, v)| k.eq_ignore_ascii_case(key) && !v.trim().is_empty())
        .map(|(_, v)| v.as_str())
}

fn strip_json_prefix(text: &str) -> &str {
    match text.find('{') {
        Some(idx) if idx > 0 => &text[idx..],
        _ => text,
    }
}

fn build_raw_text(chunks: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    for (k, v) in chunks {
        out.push('[');
        out.push_str(k);
        out.push_str("]\n");
        let char_count = v.chars().count();
        if char_count > MAX_RAW_CHARS {
            let truncated: String = v.chars().take(MAX_RAW_CHARS).collect();
            out.push_str(&truncated);
            out.push_str("\n…（已截断）");
        } else {
            out.push_str(v);
        }
        out.push_str("\n\n");
    }
    out.trim_end().to_string()
}

// =========================================================================
// WebUI / Forge Parser
// =========================================================================

fn try_parse_webui(raw: &str, p: &mut GenerationParameters) -> bool {
    if raw.trim().is_empty() {
        return false;
    }

    static STEP_RE: OnceLock<Regex> = OnceLock::new();
    static SIZE_RE: OnceLock<Regex> = OnceLock::new();
    let step_re = STEP_RE.get_or_init(|| Regex::new(r"^\s*Steps:\s*\d+").unwrap());
    let size_re = SIZE_RE.get_or_init(|| Regex::new(r"(?i)(\d+)\s*[x×]\s*(\d+)").unwrap());

    let text = raw.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.split('\n').collect();

    let mut step_line_idx: Option<usize> = None;
    for (i, line) in lines.iter().enumerate() {
        if step_re.is_match(line) {
            step_line_idx = Some(i);
        }
    }

    if step_line_idx.is_none()
        && !text.contains("Negative prompt:")
        && !text.contains("Model hash:")
        && !text.contains("CFG scale:")
    {
        return false;
    }

    let (prompt_part, param_line) = match step_line_idx {
        Some(idx) => (lines[..idx].join("\n"), lines[idx..].join(" ")),
        None => (text.clone(), String::new()),
    };

    if let Some(neg_idx) = prompt_part.find("Negative prompt:") {
        p.positive_prompt = prompt_part[..neg_idx].trim().to_string();
        p.negative_prompt = prompt_part[neg_idx + "Negative prompt:".len()..]
            .trim()
            .to_string();
    } else {
        p.positive_prompt = prompt_part.trim().to_string();
    }

    for segment in split_webui_params(&param_line) {
        let Some(colon) = segment.find(':') else { continue };
        if colon == 0 {
            continue;
        }
        let key = segment[..colon].trim();
        let value = segment[colon + 1..].trim().trim_matches('"');
        if key.is_empty() || value.is_empty() {
            continue;
        }

        match key.to_ascii_lowercase().as_str() {
            "steps" => p.steps = value.parse().ok(),
            "sampler" => p.sampler = Some(value.to_string()),
            "schedule type" | "scheduler" => p.scheduler = Some(value.to_string()),
            "cfg scale" | "cfg" => p.cfg_scale = value.parse().ok(),
            "seed" => {
                if let Ok(seed) = value.parse::<i64>() {
                    p.seed = Some(seed);
                } else {
                    p.extra.insert("Seed".into(), value.to_string());
                }
            }
            "size" => {
                if let Some(caps) = size_re.captures(value) {
                    p.width = caps.get(1).and_then(|m| m.as_str().parse().ok());
                    p.height = caps.get(2).and_then(|m| m.as_str().parse().ok());
                }
            }
            "model" => p.model = Some(value.to_string()),
            "model hash" => p.model_hash = Some(value.to_string()),
            "vae" => p.vae = Some(value.to_string()),
            "clip skip" => p.clip_skip = Some(value.to_string()),
            "denoising strength" => p.denoise = value.parse().ok(),
            _ => {
                p.extra.insert(key.to_string(), value.to_string());
            }
        }
    }

    p.source = "Stable Diffusion WebUI".into();
    true
}

/// 拆分 `Key1: Val1, Key2: Val2`，支持值内含逗号和双引号包裹的值。
fn split_webui_params(line: &str) -> Vec<&str> {
    static KEY_START_RE: OnceLock<Regex> = OnceLock::new();
    let key_re =
        KEY_START_RE.get_or_init(|| Regex::new(r"^[A-Za-z][A-Za-z0-9 _\-/]*:\s").unwrap());

    let mut segments = Vec::new();
    let mut start = 0;
    let bytes = line.as_bytes();
    let mut in_quotes = false;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' && (i == 0 || bytes[i - 1] != b'\\') {
            in_quotes = !in_quotes;
        } else if bytes[i] == b',' && !in_quotes {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && key_re.is_match(&line[j..]) {
                segments.push(&line[start..i]);
                start = j;
                i = j;
                continue;
            }
        }
        i += 1;
    }
    if start < line.len() {
        segments.push(&line[start..]);
    }
    segments
}

// =========================================================================
// ComfyUI Parser
// =========================================================================

const NON_CONDITIONING_INPUTS: &[&str] = &[
    "model",
    "clip",
    "vae",
    "latent_image",
    "samples",
    "image",
    "images",
    "clip_vision",
    "control_net",
    "style_model",
    "ipadapter",
    "mask",
    "upscale_model",
    "lora",
    "sample",
    "pixels",
];

pub fn try_parse_comfyui(json_str: &str, p: &mut GenerationParameters) -> bool {
    let Ok(Value::Object(root)) = serde_json::from_str::<Value>(json_str) else {
        return false;
    };

    let mut nodes: BTreeMap<String, &Map<String, Value>> = BTreeMap::new();
    for (k, v) in &root {
        if let Some(obj) = v.as_object() {
            if obj.contains_key("class_type") {
                nodes.insert(k.clone(), obj);
            }
        }
    }
    if nodes.is_empty() {
        return false;
    }

    p.source = "ComfyUI".into();

    let host = nodes
        .values()
        .copied()
        .find(|n| {
            class_name(n).to_ascii_lowercase().contains("ksampler")
                && is_link(node_input(Some(n), "positive"))
                && is_link(node_input(Some(n), "negative"))
        })
        .or_else(|| {
            nodes.values().copied().find(|n| {
                is_link(node_input(Some(n), "positive"))
                    && is_link(node_input(Some(n), "negative"))
            })
        });

    let mut pos_texts = Vec::new();
    let mut neg_texts = Vec::new();
    if let Some(h) = host {
        collect_texts(
            &nodes,
            link_id(node_input(Some(h), "positive")),
            0,
            &mut pos_texts,
            &mut HashSet::new(),
        );
        collect_texts(
            &nodes,
            link_id(node_input(Some(h), "negative")),
            0,
            &mut neg_texts,
            &mut HashSet::new(),
        );
    }

    if !pos_texts.is_empty() {
        p.positive_prompt = dedup_join(&pos_texts, "\n");
    }
    if !neg_texts.is_empty() {
        p.negative_prompt = dedup_join(&neg_texts, "\n");
    }

    if pos_texts.is_empty() && neg_texts.is_empty() {
        let mut all = Vec::new();
        for node in nodes.values() {
            if let Some(t) = node_input(Some(node), "text").and_then(|v| v.as_str()) {
                if !t.trim().is_empty() && !all.iter().any(|x| x == t) {
                    all.push(t.to_string());
                }
            }
        }
        if all.len() == 1 {
            p.positive_prompt = all[0].clone();
        } else if all.len() >= 2 {
            p.positive_prompt = all[0].clone();
            p.negative_prompt = all[1].clone();
        }
    }

    p.seed = val_i64(node_input(host, "seed"))
        .or_else(|| val_i64(node_input(host, "noise_seed")))
        .or_else(|| val_i64(node_input(find_node(&nodes, "RandomNoise"), "noise_seed")))
        .or_else(|| val_i64(node_input(find_node(&nodes, "RandomNoise"), "seed")));

    p.steps = val_i32(node_input(host, "steps"))
        .or_else(|| val_i32(node_input(find_node(&nodes, "BasicScheduler"), "steps")))
        .or_else(|| val_i32(node_input(find_node(&nodes, "Scheduler"), "steps")));

    p.sampler = val_str(node_input(host, "sampler_name"))
        .or_else(|| val_str(node_input(find_node(&nodes, "KSamplerSelect"), "sampler_name")));

    p.scheduler = val_str(node_input(host, "scheduler"))
        .or_else(|| val_str(node_input(find_node(&nodes, "BasicScheduler"), "scheduler")));

    p.cfg_scale = val_f64(node_input(host, "cfg"))
        .or_else(|| val_f64(node_input(find_node(&nodes, "CFGGuider"), "cfg")))
        .or_else(|| val_f64(node_input(find_node(&nodes, "Guider"), "cfg")));

    p.denoise = val_f64(node_input(host, "denoise"))
        .or_else(|| val_f64(node_input(find_node(&nodes, "BasicScheduler"), "denoise")));

    resolve_comfy_size(&nodes, host, p);

    for node in nodes.values() {
        if let Some(ckpt) = val_str(node_input(Some(node), "ckpt_name")) {
            if !ckpt.trim().is_empty() && p.model.is_none() {
                p.model = Some(ckpt);
            }
        }
        if let Some(unet) = val_str(node_input(Some(node), "unet_name")) {
            if !unet.trim().is_empty() && p.model.is_none() {
                p.model = Some(unet);
            }
        } else if p.model.is_none() && is_diffusion_model_node(class_name(node)) {
            if let Some(m) = val_str(node_input(Some(node), "model_name")) {
                if !m.trim().is_empty() {
                    p.model = Some(m);
                }
            }
        }
        if let Some(vae) = val_str(node_input(Some(node), "vae_name")) {
            if !vae.trim().is_empty() && p.vae.is_none() {
                p.vae = Some(vae);
            }
        }
    }

    let mut loras = Vec::new();
    for node in nodes.values() {
        let cls = class_name(node);
        let lower = cls.to_ascii_lowercase();
        if lower.contains("clipsetlastlayer") {
            if let Some(stop_at) = val_i32(node_input(Some(node), "stop_at_clip_layer")) {
                p.clip_skip = Some(stop_at.unsigned_abs().to_string());
            }
        }
        if lower.contains("loraloader") {
            if let Some(name) = val_str(node_input(Some(node), "lora_name")) {
                if !name.trim().is_empty() {
                    let entry = match val_f64(node_input(Some(node), "strength_model")) {
                        Some(s) => format!("{name} ({})", format_compact_f64(s)),
                        None => name,
                    };
                    if !loras.contains(&entry) {
                        loras.push(entry);
                    }
                }
            }
        }
    }

    if !loras.is_empty() {
        p.extra.insert("LoRA".into(), loras.join(", "));
    }
    if let Some(prefix) = val_str(node_input(find_node(&nodes, "SaveImage"), "filename_prefix")) {
        if !prefix.trim().is_empty() {
            p.extra.insert("输出前缀".into(), prefix);
        }
    }
    p.extra.insert("节点数".into(), nodes.len().to_string());

    true
}

fn class_name(node: &Map<String, Value>) -> &str {
    node.get("class_type").and_then(|v| v.as_str()).unwrap_or("")
}

fn is_diffusion_model_node(cls: &str) -> bool {
    let lower = cls.to_ascii_lowercase();
    !lower.contains("upscale")
        && !lower.contains("sam")
        && !lower.contains("controlnet")
        && !lower.contains("detailer")
        && !lower.contains("ultralytics")
}

fn node_input<'a>(node: Option<&'a Map<String, Value>>, key: &str) -> Option<&'a Value> {
    node?.get("inputs")?.as_object()?.get(key)
}

fn is_link(val: Option<&Value>) -> bool {
    link_id(val).is_some()
}

fn link_id(val: Option<&Value>) -> Option<String> {
    let arr = val?.as_array()?;
    if arr.len() < 2 {
        return None;
    }
    arr[0]
        .as_str()
        .map(|s| s.to_string())
        .or_else(|| arr[0].as_i64().map(|n| n.to_string()))
}

fn find_node<'a>(
    nodes: &BTreeMap<String, &'a Map<String, Value>>,
    keyword: &str,
) -> Option<&'a Map<String, Value>> {
    let kw = keyword.to_ascii_lowercase();
    nodes
        .values()
        .copied()
        .find(|n| class_name(n).to_ascii_lowercase().contains(&kw))
}

const MAX_COLLECT_TEXT_DEPTH: usize = 64;

fn collect_texts(
    nodes: &BTreeMap<String, &Map<String, Value>>,
    id: Option<String>,
    depth: usize,
    output: &mut Vec<String>,
    visited: &mut HashSet<String>,
) {
    if depth >= MAX_COLLECT_TEXT_DEPTH {
        return;
    }
    let Some(id) = id else { return };
    if id.is_empty() || !visited.insert(id.clone()) {
        return;
    }
    let Some(node) = nodes.get(&id) else { return };
    let Some(inputs) = node.get("inputs").and_then(|v| v.as_object()) else {
        return;
    };

    let mut found_leaf = false;
    for key in ["text", "text_g", "text_l", "prompt"] {
        if let Some(v) = inputs.get(key) {
            if let Some(s) = v.as_str() {
                if !s.trim().is_empty() {
                    output.push(s.to_string());
                    found_leaf = true;
                }
            }
        }
    }
    if found_leaf {
        return;
    }

    if inputs.len() <= 2 {
        if let Some(s) = inputs.get("string").and_then(|v| v.as_str()) {
            if !s.is_empty() {
                output.push(s.to_string());
                return;
            }
        }
    }

    for (k, v) in inputs {
        if NON_CONDITIONING_INPUTS.iter().any(|x| x.eq_ignore_ascii_case(k)) {
            continue;
        }
        if let Some(child_id) = link_id(Some(v)) {
            collect_texts(nodes, Some(child_id), depth + 1, output, visited);
        }
    }
}

fn resolve_comfy_size(
    nodes: &BTreeMap<String, &Map<String, Value>>,
    host: Option<&Map<String, Value>>,
    p: &mut GenerationParameters,
) {
    if let Some(latent_id) = link_id(node_input(host, "latent_image")) {
        let mut queue = VecDeque::new();
        let mut seen = HashSet::new();
        queue.push_back((latent_id, 0usize));

        while let Some((id, depth)) = queue.pop_front() {
            if depth > 10 || id.is_empty() || !seen.insert(id.clone()) {
                continue;
            }
            let Some(node) = nodes.get(&id) else { continue };
            if let (Some(w), Some(h)) = (
                val_i32(node_input(Some(node), "width")),
                val_i32(node_input(Some(node), "height")),
            ) {
                if w > 0 && h > 0 {
                    p.width = Some(w);
                    p.height = Some(h);
                    return;
                }
            }
            if let Some(inputs) = node.get("inputs").and_then(|v| v.as_object()) {
                for v in inputs.values() {
                    if let Some(cid) = link_id(Some(v)) {
                        queue.push_back((cid, depth + 1));
                    }
                }
            }
        }
    }

    for node in nodes.values() {
        if !class_name(node).to_ascii_lowercase().contains("latent") {
            continue;
        }
        if let (Some(w), Some(h)) = (
            val_i32(node_input(Some(node), "width")),
            val_i32(node_input(Some(node), "height")),
        ) {
            if w >= 64 && h >= 64 {
                p.width = Some(w);
                p.height = Some(h);
                return;
            }
        }
    }

    for node in nodes.values() {
        if let (Some(w), Some(h)) = (
            val_i32(node_input(Some(node), "width")),
            val_i32(node_input(Some(node), "height")),
        ) {
            if w >= 64 && h >= 64 {
                p.width = Some(w);
                p.height = Some(h);
                return;
            }
        }
    }
}

// =========================================================================
// NovelAI Parser
// =========================================================================

fn try_parse_novelai(json_str: &str, p: &mut GenerationParameters, desc: Option<&str>) -> bool {
    let trimmed = json_str.trim_start();
    if !trimmed.starts_with('{') {
        return false;
    }
    let Ok(Value::Object(root)) = serde_json::from_str::<Value>(trimmed) else {
        return false;
    };
    if root.contains_key("class_type") {
        return false;
    }

    let looks_like = root.contains_key("noise_schedule")
        || root.contains_key("uc")
        || (root.contains_key("prompt")
            && (root.contains_key("sampler") || root.contains_key("scale")));
    if !looks_like {
        return false;
    }

    p.source = "NovelAI".into();
    let prompt = val_str(root.get("prompt"))
        .unwrap_or_default()
        .trim()
        .to_string();
    p.positive_prompt = if prompt.is_empty() {
        desc.unwrap_or("").trim().to_string()
    } else {
        prompt
    };
    p.negative_prompt = val_str(root.get("uc")).unwrap_or_default().trim().to_string();
    p.steps = val_i32(root.get("steps"));
    p.sampler = val_str(root.get("sampler"));
    p.seed = val_i64(root.get("seed"));
    p.cfg_scale = val_f64(root.get("scale"));
    p.width = val_i32(root.get("width"));
    p.height = val_i32(root.get("height"));

    if let Some(ns) = val_str(root.get("noise_schedule")) {
        if !ns.trim().is_empty() {
            p.scheduler = Some(ns);
        }
    }

    for (key, label) in [("sm", "SMEA"), ("sm_dyn", "SMEA+DYN")] {
        if let Some(b) = root.get(key).and_then(|v| v.as_bool()) {
            p.extra.insert(label.into(), if b { "开" } else { "关" }.into());
        }
    }
    for (key, label) in [
        ("dynamic_thresholding", "动态阈值"),
        ("cfg_rescale", "CFG Rescale"),
        ("ucPreset", "UC Preset"),
        ("qualityToggle", "Quality Tags"),
    ] {
        if let Some(s) = val_str_any(root.get(key)) {
            if !s.trim().is_empty() {
                p.extra.entry(label.into()).or_insert(s);
            }
        }
    }
    if let Some(m) = val_str(root.get("model")) {
        if !m.trim().is_empty() {
            p.model = Some(m);
        }
    }

    true
}

fn val_str(v: Option<&Value>) -> Option<String> {
    v?.as_str().map(|s| s.to_string())
}

fn val_str_any(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn val_i32(v: Option<&Value>) -> Option<i32> {
    match v? {
        Value::Number(n) => n.as_i64().map(|x| x as i32).or_else(|| n.as_f64().map(|f| f as i32)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn val_i64(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn val_f64(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn dedup_join(items: &[String], sep: &str) -> String {
    let mut out = Vec::new();
    for item in items {
        if !out.contains(item) {
            out.push(item.clone());
        }
    }
    out.join(sep)
}

fn format_compact_f64(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comfyui_parser_handles_i32_min_clip_skip_and_deep_chains() {
        let mut root = serde_json::Map::new();
        root.insert(
            "clip_skip".into(),
            serde_json::json!({
                "class_type": "CLIPSetLastLayer",
                "inputs": { "stop_at_clip_layer": i32::MIN }
            }),
        );
        // 构造超过递归上限的深链表，确保不会栈溢出
        for i in 1..=120 {
            root.insert(
                format!("n{i}"),
                serde_json::json!({
                    "class_type": "ConditioningCombine",
                    "inputs": { "conditioning_1": [format!("n{}", i + 1), 0] }
                }),
            );
        }
        root.insert(
            "sampler".into(),
            serde_json::json!({
                "class_type": "KSampler",
                "inputs": {
                    "positive": ["n1", 0],
                    "negative": ["n1", 0],
                    "steps": 20
                }
            }),
        );

        let mut p = GenerationParameters::default();
        assert!(try_parse_comfyui(&Value::Object(root).to_string(), &mut p));
        assert_eq!(p.clip_skip.as_deref(), Some("2147483648"));
    }
}
