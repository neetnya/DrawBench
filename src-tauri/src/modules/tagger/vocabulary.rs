use super::models::{TagCategory, TagEntry, TagHit, TagResult, TaggerOptions};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

pub struct TagVocabulary {
    pub model_name: String,
    pub entries: Vec<TagEntry>,
    pub rating_count: usize,
    pub general_start: usize,
    pub character_start: usize,
    raw_names: HashSet<String>,
    display_to_raw: HashMap<String, String>,
}

impl TagVocabulary {
    pub fn load(csv_path: &Path) -> Result<Self, String> {
        let file = File::open(csv_path)
            .map_err(|e| format!("打开标签 CSV 失败（{}）：{e}", csv_path.display()))?;
        let mut reader = BufReader::new(file);
        let mut header = String::new();
        let bytes = reader
            .read_line(&mut header)
            .map_err(|e| format!("读取标签 CSV 表头失败：{e}"))?;
        if bytes == 0 {
            return Err("标签 CSV 为空".into());
        }

        let mut entries = Vec::with_capacity(12000);
        let mut line = String::new();
        loop {
            line.clear();
            let n = reader
                .read_line(&mut line)
                .map_err(|e| format!("读取标签 CSV 失败：{e}"))?;
            if n == 0 {
                break;
            }
            let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
            if trimmed.is_empty() {
                continue;
            }
            let Some(c1) = trimmed.find(',') else { continue };
            let Some(c_last) = trimmed.rfind(',') else { continue };
            if c_last <= c1 {
                continue;
            }
            let Some(c_prev) = trimmed[..c_last].rfind(',') else { continue };
            if c_prev <= c1 {
                continue;
            }

            let name = trimmed[c1 + 1..c_prev].to_string();
            let cat_str = &trimmed[c_prev + 1..c_last];
            let count_str = &trimmed[c_last + 1..];
            let Ok(cat) = cat_str.parse::<i32>() else { continue };
            let count = count_str.parse::<i64>().unwrap_or(0);
            entries.push(TagEntry {
                name,
                category: cat,
                _count: count,
            });
        }

        if entries.is_empty() {
            return Err("标签 CSV 没有有效行".into());
        }

        let mut raw_names = HashSet::with_capacity(entries.len());
        let mut display_to_raw = HashMap::with_capacity(entries.len());
        for entry in &entries {
            raw_names.insert(entry.name.clone());
            let shown = entry.name.replace('_', " ");
            if shown != entry.name {
                display_to_raw
                    .entry(shown)
                    .or_insert_with(|| entry.name.clone());
            }
        }

        let mut rating_count = 0usize;
        while rating_count < entries.len() && entries[rating_count].category == 9 {
            rating_count += 1;
        }

        let mut general_start: Option<usize> = None;
        let mut character_start = entries.len();
        for (i, e) in entries.iter().enumerate() {
            if general_start.is_none() && e.category == 0 {
                general_start = Some(i);
            }
            if e.category == 4 {
                character_start = i;
                break;
            }
        }
        let general_start = general_start.unwrap_or(rating_count);
        if character_start < general_start {
            character_start = entries.len();
        }

        let model_name = csv_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();

        Ok(Self {
            model_name,
            entries,
            rating_count,
            general_start,
            character_start,
            raw_names,
            display_to_raw,
        })
    }

    pub fn evaluate(&self, probs: &[f32], options: &TaggerOptions) -> Result<TagResult, String> {
        if probs.len() < self.entries.len() {
            return Err(format!(
                "模型输出维度({})与词表({})不匹配",
                probs.len(),
                self.entries.len()
            ));
        }

        let mut hits = Vec::with_capacity(64);
        let char_thr = options.character_threshold as f32;
        let gen_thr = options.threshold as f32;

        // 角色标签优先，再通用标签
        for i in self.character_start..self.entries.len() {
            let p = probs[i];
            if p > char_thr {
                hits.push(TagHit {
                    name: self.entries[i].name.clone(),
                    score: p,
                    category: TagCategory::Character,
                });
            }
        }

        let general_end = self.character_start.min(self.entries.len());
        for i in self.general_start..general_end {
            let p = probs[i];
            if p > gen_thr {
                hits.push(TagHit {
                    name: self.entries[i].name.clone(),
                    score: p,
                    category: TagCategory::General,
                });
            }
        }

        let mut rating = String::new();
        let mut rating_score = 0.0_f32;
        for i in 0..self.rating_count.min(probs.len()) {
            if probs[i] > rating_score {
                rating_score = probs[i];
                rating = self.entries[i].name.clone();
            }
        }

        let text = hits
            .iter()
            .map(|h| h.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let copy_text = format_copy(&hits, options);

        Ok(TagResult {
            text,
            copy_text,
            tags: hits,
            rating,
            rating_score,
        })
    }

    pub fn resolve_raw_name(&self, token: &str) -> String {
        if self.raw_names.contains(token) {
            return token.to_string();
        }
        if let Some(raw) = self.display_to_raw.get(token) {
            return raw.clone();
        }
        token.to_string()
    }
}

pub fn restore_hits(stored_text: &str, vocab: Option<&TagVocabulary>) -> Vec<TagHit> {
    if stored_text.trim().is_empty() {
        return Vec::new();
    }
    stored_text
        .split(", ")
        .filter_map(|part| {
            let token = unescape_parens(part.trim());
            if token.is_empty() {
                return None;
            }
            let name = match vocab {
                Some(v) => v.resolve_raw_name(&token),
                None => token,
            };
            Some(TagHit {
                name,
                score: 0.0,
                category: TagCategory::General,
            })
        })
        .collect()
}

pub fn format_copy(hits: &[TagHit], options: &TaggerOptions) -> String {
    if hits.is_empty() {
        return String::new();
    }
    let mut ordered: Vec<&TagHit> = hits.iter().collect();
    if options.sort_by_score {
        ordered.sort_by(|a, b| b.score.total_cmp(&a.score));
    }

    let parts: Vec<String> = ordered
        .into_iter()
        .map(|h| {
            let mut name = if options.replace_underscore {
                h.name.replace('_', " ")
            } else {
                h.name.clone()
            };
            if options.escape_parens {
                name = name.replace('(', "\\(").replace(')', "\\)");
            }
            name
        })
        .collect();

    let joined = parts.join(", ");
    if options.trailing_comma {
        format!("{joined}, ")
    } else {
        joined
    }
}

fn unescape_parens(text: &str) -> String {
    if !text.contains('\\') {
        text.to_string()
    } else {
        text.replace("\\(", "(").replace("\\)", ")")
    }
}
