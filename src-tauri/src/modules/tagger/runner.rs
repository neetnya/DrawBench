use super::models::{TaggerItemUpdate, TaggerOptions};
use super::onnx::{ExecutionDevice, OnnxTagger};
use super::preprocess::prepare_wd14_input;
use super::results::ResultWriter;
use super::vocabulary::TagVocabulary;
use parking_lot::{Condvar, Mutex};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::sync_channel;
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

impl Default for PauseFlag {
    fn default() -> Self {
        Self::new()
    }
}

pub struct TaggerBatchOutcome {
    pub ok: usize,
    pub failed: usize,
    pub cancelled: bool,
    pub total_ms: u64,
    pub total_infer_ms: u64,
    pub provider: String,
}

struct PreprocessedItem {
    idx: usize,
    result: Result<Vec<f32>, String>,
}

fn default_preprocess_workers(total: usize, is_gpu: bool) -> usize {
    if total <= 1 {
        return 1;
    }
    let cpus = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    if is_gpu {
        // GPU 推理时 CPU 空闲，多开预处理线程喂饱 GPU 流水线
        cpus.clamp(2, 6).min(total)
    } else {
        // CPU 推理时仅开 1 个后台预解码线程，与主线程推理重叠且不与 ORT 争抢核心
        1
    }
}

/// 并行流水线批量反推引擎：多线程并行解码/缩放 -> 有界队列 -> GPU/CPU 推理（CUDA 自动合批）-> 定期落盘。
#[allow(clippy::too_many_arguments)]
pub fn run_batch_blocking(
    files: &[PathBuf],
    model_path: &Path,
    csv_path: &Path,
    threads: usize,
    device: ExecutionDevice,
    options: &TaggerOptions,
    writer: Option<&ResultWriter>,
    pause: Arc<PauseFlag>,
    cancel: Arc<AtomicBool>,
    on_update: impl Fn(TaggerItemUpdate),
) -> Result<TaggerBatchOutcome, String> {
    let vocab = TagVocabulary::load(csv_path)?;
    let mut tagger = OnnxTagger::load(model_path, threads, device)?;
    tagger.warmup()?;

    let total = files.len();
    let provider = tagger.provider.to_string();
    let batch_start = Instant::now();
    if total == 0 {
        return Ok(TaggerBatchOutcome {
            ok: 0,
            failed: 0,
            cancelled: false,
            total_ms: 0,
            total_infer_ms: 0,
            provider,
        });
    }

    let input_size = tagger.input_size;
    let is_gpu = tagger.is_gpu();
    let mut max_batch = tagger.preferred_batch_size();
    let worker_count = default_preprocess_workers(total, is_gpu);
    let chan_cap = (worker_count * 2).clamp(2, 12);

    let mut ok_count = 0usize;
    let mut fail_count = 0usize;
    let mut total_infer_ms = 0u64;
    let mut cancelled = false;

    let emit_failed = |path_str: String,
                       err: String,
                       done_count: usize,
                       on_update: &dyn Fn(TaggerItemUpdate)| {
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
            done_count,
            total_count: total,
        });
    };

    let next_idx = AtomicUsize::new(0);
    let (tx, rx) = sync_channel::<PreprocessedItem>(chan_cap);

    std::thread::scope(|scope| {
        for _ in 0..worker_count {
            let tx_w = tx.clone();
            let pause_w = pause.clone();
            let cancel_w = cancel.clone();
            let next_ref = &next_idx;
            scope.spawn(move || loop {
                if cancel_w.load(Ordering::Relaxed) {
                    break;
                }
                pause_w.wait_if_paused(&cancel_w);
                if cancel_w.load(Ordering::Relaxed) {
                    break;
                }
                let idx = next_ref.fetch_add(1, Ordering::Relaxed);
                if idx >= total {
                    break;
                }
                let res = prepare_wd14_input(&files[idx], input_size).map(|(tensor, _, _)| tensor);
                if tx_w.send(PreprocessedItem { idx, result: res }).is_err() {
                    break;
                }
            });
        }
        // 释放主线程持有的发送端，确保所有 worker 结束后 rx.recv() 正常返回 Err
        drop(tx);

        loop {
            pause.wait_if_paused(&cancel);
            if cancel.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }

            let first = match rx.recv() {
                Ok(item) => item,
                Err(_) => {
                    cancelled = cancel.load(Ordering::Relaxed);
                    break;
                }
            };

            if cancel.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }

            let mut ready_batch: Vec<(usize, Vec<f32>)> = Vec::with_capacity(max_batch);
            match first.result {
                Ok(data) => ready_batch.push((first.idx, data)),
                Err(err) => {
                    fail_count += 1;
                    let path_str = files[first.idx].to_string_lossy().to_string();
                    emit_failed(path_str, err, ok_count + fail_count, &on_update);
                    continue;
                }
            }

            // 非阻塞拉取队列中已预处理完成的图片组成微批次（CUDA 动态 batch 提速，无额外等待）
            while ready_batch.len() < max_batch {
                match rx.try_recv() {
                    Ok(item) => match item.result {
                        Ok(data) => ready_batch.push((item.idx, data)),
                        Err(err) => {
                            fail_count += 1;
                            let path_str = files[item.idx].to_string_lossy().to_string();
                            emit_failed(path_str, err, ok_count + fail_count, &on_update);
                        }
                    },
                    Err(_) => break,
                }
            }

            let done_before = ok_count + fail_count;
            for &(idx, _) in &ready_batch {
                on_update(TaggerItemUpdate {
                    path: files[idx].to_string_lossy().to_string(),
                    state: "running".into(),
                    tag_count: 0,
                    tags: String::new(),
                    copy_text: String::new(),
                    rating: String::new(),
                    rating_score: 0.0,
                    elapsed_ms: 0,
                    error: None,
                    done_count: done_before,
                    total_count: total,
                });
            }

            let batch_len = ready_batch.len();
            let infer_start = Instant::now();
            let infer_results: Vec<(usize, Result<Vec<f32>, String>)> = if batch_len == 1 {
                let (idx, data) = ready_batch.pop().unwrap();
                vec![(idx, tagger.run(data))]
            } else {
                let per_img = input_size * input_size * 3;
                let mut combined = Vec::with_capacity(per_img * batch_len);
                let indices: Vec<usize> = ready_batch.iter().map(|(i, _)| *i).collect();
                for (_, data) in &ready_batch {
                    combined.extend_from_slice(data);
                }
                match tagger.run_batch(combined, batch_len) {
                    Ok(probs_list) => indices
                        .into_iter()
                        .zip(probs_list.into_iter().map(Ok))
                        .collect(),
                    Err(_) => {
                        // 兼容部分声称动态维度但实际仅支持 batch=1 的模型，永久降级为单张推理避免每批重复失败
                        max_batch = 1;
                        ready_batch
                            .into_iter()
                            .map(|(idx, data)| (idx, tagger.run(data)))
                            .collect()
                    }
                }
            };
            let batch_infer_ms = infer_start.elapsed().as_millis() as u64;
            let per_item_ms = (batch_infer_ms / batch_len.max(1) as u64).max(1);
            let mut batch_any_ok = false;

            for (idx, probs_res) in infer_results {
                let file = &files[idx];
                let path_str = file.to_string_lossy().to_string();
                let completed_next = ok_count + fail_count + 1;
                let flush = completed_next.is_multiple_of(8) || completed_next == total;

                let step = probs_res.and_then(|probs| {
                    let res = vocab.evaluate(&probs, options)?;
                    if let Some(w) = writer {
                        w.write(file, &res, flush)?;
                    }
                    Ok(res)
                });

                match step {
                    Ok(res) => {
                        ok_count += 1;
                        batch_any_ok = true;
                        on_update(TaggerItemUpdate {
                            path: path_str,
                            state: "done".into(),
                            tag_count: res.tags.len(),
                            tags: res.text,
                            copy_text: res.copy_text,
                            rating: res.rating,
                            rating_score: res.rating_score,
                            elapsed_ms: per_item_ms,
                            error: None,
                            done_count: ok_count + fail_count,
                            total_count: total,
                        });
                    }
                    Err(err) => {
                        fail_count += 1;
                        emit_failed(path_str, err, ok_count + fail_count, &on_update);
                    }
                }
            }

            if batch_any_ok {
                total_infer_ms += batch_infer_ms;
            }
        }

        // 取消时立刻释放接收端，唤醒可能阻塞在 tx.send() 的预处理线程，避免 scope join 死锁
        drop(rx);
    });

    if let Some(w) = writer {
        w.flush()?;
    }

    Ok(TaggerBatchOutcome {
        ok: ok_count,
        failed: fail_count,
        cancelled,
        total_ms: batch_start.elapsed().as_millis() as u64,
        total_infer_ms,
        provider,
    })
}
