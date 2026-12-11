use super::models::{SavedRecord, TagResult, TaggerOptions};
use crate::core::logging;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

const HEADER: &str = "文件名,目录,标签数,评级,评级分,标签";

struct WriterInner {
    lines: Vec<String>,
    index: HashMap<String, usize>,
    loaded: bool,
    load_failed: bool,
    dirty: bool,
}

pub struct ResultWriter {
    csv_path: PathBuf,
    inner: Mutex<WriterInner>,
}

impl ResultWriter {
    pub fn new(csv_path: PathBuf) -> Self {
        Self {
            csv_path,
            inner: Mutex::new(WriterInner {
                lines: Vec::new(),
                index: HashMap::new(),
                loaded: false,
                load_failed: false,
                dirty: false,
            }),
        }
    }

    pub fn get_records(&self) -> Vec<SavedRecord> {
        let mut g = self.inner.lock();
        self.ensure_loaded(&mut g);
        g.lines
            .iter()
            .filter_map(|line| parse_record_line(line))
            .collect()
    }

    pub fn remove(&self, image_path: &Path) -> Result<(), String> {
        let mut g = self.inner.lock();
        self.ensure_loaded(&mut g);
        let key = key_from_path(image_path);
        let Some(at) = g.index.remove(&key) else {
            return Ok(());
        };
        g.lines.remove(at);
        for idx in g.index.values_mut() {
            if *idx > at {
                *idx -= 1;
            }
        }
        self.save_locked(&mut g)
    }

    pub fn clear(&self) -> Result<(), String> {
        let mut g = self.inner.lock();
        self.ensure_loaded(&mut g);
        g.lines.clear();
        g.index.clear();
        self.save_locked(&mut g)
    }

    pub fn write(
        &self,
        image_path: &Path,
        result: &TagResult,
        options: &TaggerOptions,
        flush: bool,
    ) -> Result<(), String> {
        let mut g = self.inner.lock();
        self.ensure_loaded(&mut g);
        if g.load_failed {
            return Err(format!(
                "无法读取原有结果文件（可能正被 Excel 占用），已中止写入以避免覆盖历史数据：{}",
                self.csv_path.display()
            ));
        }

        let file = image_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        let dir = image_path
            .parent()
            .and_then(|p| p.to_str())
            .unwrap_or("");
        let key = make_key(dir, file);

        let rating = if options.output_rating {
            result.rating.as_str()
        } else {
            ""
        };
        let score = if options.output_rating {
            format!("{:.4}", result.rating_score)
        } else {
            String::new()
        };

        let line = format!(
            "{},{},{},{},{},{}",
            csv_escape(file),
            csv_escape(dir),
            result.tags.len(),
            csv_escape(rating),
            score,
            csv_escape(&result.text)
        );

        if let Some(&at) = g.index.get(&key) {
            g.lines[at] = line;
        } else {
            let at = g.lines.len();
            g.index.insert(key, at);
            g.lines.push(line);
        }

        g.dirty = true;
        if flush {
            self.save_locked(&mut g)?;
        }
        Ok(())
    }

    pub fn flush(&self) -> Result<(), String> {
        let mut g = self.inner.lock();
        if !g.dirty || g.load_failed {
            return Ok(());
        }
        self.save_locked(&mut g)
    }

    fn ensure_loaded(&self, g: &mut WriterInner) {
        if g.loaded {
            return;
        }

        if !self.csv_path.is_file() {
            g.loaded = true;
            g.load_failed = false;
            return;
        }

        match fs::read_to_string(&self.csv_path) {
            Ok(content) => {
                g.loaded = true;
                g.load_failed = false;
                let text = content.trim_start_matches('\u{feff}');
                for raw in text.lines() {
                    if raw.trim().is_empty() {
                        continue;
                    }
                    let cells = split_csv(raw);
                    if cells.is_empty() {
                        continue;
                    }
                    if cells[0] == "文件名" || cells[0] == "时间" || cells[0].starts_with("时间") {
                        continue;
                    }
                    let (file, dir, tag_count, rating, score, tags) = if cells.len() >= 10 {
                        (&cells[1], &cells[2], &cells[6], &cells[7], &cells[8], &cells[9])
                    } else if cells.len() >= 6 {
                        (&cells[0], &cells[1], &cells[2], &cells[3], &cells[4], &cells[5])
                    } else {
                        continue;
                    };

                    let line = format!(
                        "{},{},{},{},{},{}",
                        csv_escape(file),
                        csv_escape(dir),
                        csv_escape(tag_count),
                        csv_escape(rating),
                        csv_escape(score),
                        csv_escape(tags),
                    );
                    let key = make_key(dir, file);
                    if let Some(&at) = g.index.get(&key) {
                        g.lines[at] = line;
                    } else {
                        let at = g.lines.len();
                        g.index.insert(key, at);
                        g.lines.push(line);
                    }
                }
            }
            Err(e) => {
                g.load_failed = true;
                logging::error(&format!(
                    "读取打标结果 CSV 失败（{}）：{e}",
                    self.csv_path.display()
                ));
            }
        }
    }

    fn save_locked(&self, g: &mut WriterInner) -> Result<(), String> {
        if let Some(parent) = self.csv_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建结果目录失败：{e}"))?;
        }
        let mut out = String::with_capacity(64 + g.lines.len() * 128);
        out.push('\u{feff}');
        out.push_str(HEADER);
        out.push_str("\r\n");
        for line in &g.lines {
            out.push_str(line);
            out.push_str("\r\n");
        }

        let tmp = self.csv_path.with_file_name(format!(
            "results.{}.tmp",
            Uuid::new_v4().simple()
        ));
        fs::write(&tmp, out.as_bytes()).map_err(|e| format!("写入临时 CSV 失败：{e}"))?;
        let mut last_err = None;
        for attempt in 0..4 {
            match fs::rename(&tmp, &self.csv_path) {
                Ok(()) => {
                    g.dirty = false;
                    return Ok(());
                }
                Err(e) => {
                    last_err = Some(e);
                    if attempt < 3 {
                        std::thread::sleep(std::time::Duration::from_millis(
                            35 * (attempt as u64 + 1),
                        ));
                    }
                }
            }
        }
        let _ = fs::remove_file(&tmp);
        Err(format!(
            "替换 results.csv 失败（文件可能正被占用）：{}",
            last_err.map(|e| e.to_string()).unwrap_or_default()
        ))
    }
}

fn parse_record_line(line: &str) -> Option<SavedRecord> {
    let cells = split_csv(line);
    if cells.len() < 6 {
        return None;
    }
    let full_path = if cells[1].is_empty() {
        cells[0].clone()
    } else {
        Path::new(&cells[1])
            .join(&cells[0])
            .to_string_lossy()
            .to_string()
    };
    Some(SavedRecord {
        file_name: cells[0].clone(),
        directory: cells[1].clone(),
        full_path,
        tag_count: cells[2].parse().unwrap_or(0),
        rating: cells[3].clone(),
        rating_score: cells[4].clone(),
        tags: cells[5].clone(),
    })
}

fn key_from_path(p: &Path) -> String {
    let file = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let dir = p.parent().and_then(|d| d.to_str()).unwrap_or("");
    make_key(dir, file)
}

fn make_key(dir: &str, file: &str) -> String {
    let norm_dir = dir
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase();
    format!("{norm_dir}\u{0001}{}", file.to_ascii_lowercase())
}

fn csv_escape(value: &str) -> String {
    if value.is_empty() {
        return String::new();
    }
    if value.contains(&[',', '"', '\n', '\r'][..]) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

fn split_csv(line: &str) -> Vec<String> {
    let mut cells = Vec::with_capacity(8);
    let mut cur = String::with_capacity(64);
    let mut quoted = false;
    let mut chars = line.chars().peekable();

    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cur.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            quoted = true;
        } else if c == ',' {
            cells.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    cells.push(cur);
    cells
}
