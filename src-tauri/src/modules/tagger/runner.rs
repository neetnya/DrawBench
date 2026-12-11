use super::models::{TaggerItemUpdate, TaggerOptions};
use super::onnx::OnnxTagger;
use super::preprocess::prepare_wd14_input;
use super::results::ResultWriter;
use super::vocabulary::TagVocabulary;
use parking_lot::{Condvar, Mutex};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

pub struct PauseFlag {
    paused: Mutex<bool>,
    cv: Condvar,
}

impl PauseFlag {
    pub fn new() -> Self {
        Self {
            paused: Mutex::new(false),
            cv: Condvar::new(),
        }
    }

    pub fn pause(&self) {
        *self.paused.lock() = true;
    }

    pub fn resume(&self) {
        let mut g = self.paused.lock();
        *g = false;
        self.cv.notify_all();
    }

    pub fn wait_if_paused(&self, cancel: &AtomicBool) {
        let mut g = self.paused.lock();
        while *g && !cancel.load(Ordering::Relaxed) {
            self.cv
                .wait_for(&mut g, std::time::Duration::from_millis(120));
        }
    }
}

pub struct TaggerBatchOutcome {
    pub ok: usize,
    pub failed: usize,
    pub cancelled: bool,
    pub total_ms: u64,
    pub total_infer_ms: u64,
}

/// 同步批量反推引擎（设计为在后台线程运行，通过回调汇报进度）。
pub fn run_batch_blocking(
    files: &[PathBuf],
    model_path: &Path,
    csv_path: &Path,
    threads: usize,
    options: &TaggerOptions,
    writer: &ResultWriter,
    pause: Arc<PauseFlag>,
    cancel: Arc<AtomicBool>,
    on_update: impl Fn(TaggerItemUpdate),
) -> Result<TaggerBatchOutcome, String> {
    let vocab = TagVocabulary::load(csv_path)?;
    let mut tagger = OnnxTagger::load(model_path, threads)?;
    tagger.warmup()?;

    let total = files.len();
    let batch_start = Instant::now();
    let mut ok_count = 0usize;
    let mut fail_count = 0usize;
    let mut total_infer_ms = 0u64;

    for (idx, file) in files.iter().enumerate() {
        pause.wait_if_paused(&cancel);
        if cancel.load(Ordering::Relaxed) {
            let _ = writer.flush();
            return Ok(TaggerBatchOutcome {
                ok: ok_count,
                failed: fail_count,
                cancelled: true,
                total_ms: batch_start.elapsed().as_millis() as u64,
                total_infer_ms,
            });
        }

        let path_str = file.to_string_lossy().to_string();
        on_update(TaggerItemUpdate {
            path: path_str.clone(),
            state: "running".into(),
            tag_count: 0,
            tags: String::new(),
            copy_text: String::new(),
            rating: String::new(),
            rating_score: 0.0,
            elapsed_ms: 0,
            error: None,
            done_count: idx,
            total_count: total,
        });

        let step = (|| -> Result<(super::models::TagResult, u64), String> {
            let (input_data, _, _) = prepare_wd14_input(file, tagger.input_size)?;
            let infer_start = Instant::now();
            let probs = tagger.run(input_data)?;
            let infer_ms = infer_start.elapsed().as_millis() as u64;
            let res = vocab.evaluate(&probs, options)?;
            // 每 8 张落一次盘，平衡安全与 IO 性能
            let flush = (idx + 1) % 8 == 0 || idx + 1 == total;
            writer.write(file, &res, options, flush)?;
            Ok((res, infer_ms))
        })();

        match step {
            Ok((res, infer_ms)) => {
                ok_count += 1;
                total_infer_ms += infer_ms;
                on_update(TaggerItemUpdate {
                    path: path_str,
                    state: "done".into(),
                    tag_count: res.tags.len(),
                    tags: res.text,
                    copy_text: res.copy_text,
                    rating: res.rating,
                    rating_score: res.rating_score,
                    elapsed_ms: infer_ms,
                    error: None,
                    done_count: idx + 1,
                    total_count: total,
                });
            }
            Err(err) => {
                fail_count += 1;
                on_update(TaggerItemUpdate {
                    path: path_str,
                    state: "failed".into(),
                    tag_count: 0,
                    tags: String::new(),
                    copy_text: String::new(),
                    rating: String::new(),
                    rating_score: 0.0,
                    elapsed_ms: 0,
                    error: Some(err),
                    done_count: idx + 1,
                    total_count: total,
                });
            }
        }
    }

    let _ = writer.flush();

    Ok(TaggerBatchOutcome {
        ok: ok_count,
        failed: fail_count,
        cancelled: false,
        total_ms: batch_start.elapsed().as_millis() as u64,
        total_infer_ms,
    })
}
