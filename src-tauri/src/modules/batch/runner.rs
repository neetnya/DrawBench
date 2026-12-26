use super::builder::{build_workflow_json, validate_workflow, Img2ImgInput};
use super::models::{BatchSettings, LoraConfigItem, WorkflowApiConfig};
use super::progress::{BatchProgressSnapshot, ComfyProgressMonitor};
use crate::core::comfy::ComfyClient;
use crate::core::image_prep;
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchRunRequest {
    pub base_url: String,
    pub workflow_ids: Vec<String>,
    pub prompts: Vec<String>,
    pub negative_prompt: String,
    pub count_per_prompt: usize,
    pub date_suffix: String,
    pub fixed_seed: Option<i64>,
    #[serde(default = "default_true")]
    pub lock_seed: bool,
    #[serde(default)]
    pub global_lock_seed: bool,
    #[serde(default)]
    pub img2img_paths: Vec<String>,
    #[serde(default)]
    pub img2img_path: Option<String>,
    #[serde(default)]
    pub img2img_max_pixels: Option<i64>,
    #[serde(default)]
    pub img2img_max_long_edge: Option<i32>,
    #[serde(default)]
    pub img2img_denoise: Option<f64>,
    #[serde(default)]
    pub queued_loras: Vec<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchRunSummary {
    pub submitted: usize,
    pub completed: usize,
    pub failed: usize,
    pub cancelled: bool,
    pub message: String,
}

fn random_seed() -> i64 {
    rand::thread_rng().gen_range(1..=9_999_999_999_999i64)
}

pub async fn run_batch(
    req: BatchRunRequest,
    settings: BatchSettings,
    cancel: CancellationToken,
    emit_log: Arc<dyn Fn(String) + Send + Sync>,
    emit_progress: Arc<dyn Fn(BatchProgressSnapshot) + Send + Sync>,
) -> Result<BatchRunSummary, String> {
    let workflows: Vec<WorkflowApiConfig> = settings
        .workflows
        .iter()
        .filter(|w| {
            req.workflow_ids
                .iter()
                .any(|id| id.eq_ignore_ascii_case(&w.id))
        })
        .cloned()
        .collect();

    if workflows.is_empty() {
        return Err("请至少勾选一个工作流。".into());
    }
    for wf in &workflows {
        validate_workflow(wf)?;
    }

    let prompts: Vec<String> = req
        .prompts
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if prompts.is_empty() {
        return Err("请至少输入一条正向提示词。".into());
    }

    let count_per_prompt = req.count_per_prompt.clamp(1, 500);
    let client_id = format!("DrawBench-{}", uuid::Uuid::new_v4().simple());
    let client = ComfyClient::new(&req.base_url, Some(&client_id));

    let queue_status = client.get_queue().await;
    if !queue_status.reachable {
        return Err(format!(
            "无法连接到 ComfyUI（{}），请检查服务是否已启动。",
            client.base_url()
        ));
    }
    emit_log(format!(
        "[INFO] 已连接 ComfyUI（运行中 {}，排队中 {}）",
        queue_status.running, queue_status.pending
    ));

    // 整理图生图队列（兼容单张 img2img_path 与多张 img2img_paths）
    let mut raw_i2i_paths: Vec<String> = req
        .img2img_paths
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if raw_i2i_paths.is_empty() {
        if let Some(single) = req
            .img2img_path
            .as_deref()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            raw_i2i_paths.push(single.to_string());
        }
    }

    let max_px = req
        .img2img_max_pixels
        .unwrap_or(settings.img2img_max_pixels)
        .clamp(65536, 64_000_000) as u64;
    let max_edge = req
        .img2img_max_long_edge
        .unwrap_or(settings.img2img_max_long_edge)
        .clamp(64, 16_384) as u32;
    let raw_denoise = req.img2img_denoise.unwrap_or(settings.img2img_denoise);
    let i2i_denoise = if raw_denoise.is_finite() {
        raw_denoise.clamp(0.0, 1.0)
    } else {
        settings.img2img_denoise.clamp(0.0, 1.0)
    };

    let mut prepared_i2i: Vec<Option<Img2ImgInput>> = Vec::new();
    if raw_i2i_paths.is_empty() {
        prepared_i2i.push(None);
    } else {
        for path_str in &raw_i2i_paths {
            if cancel.is_cancelled() {
                return Err("已取消。".into());
            }
            emit_log(format!("[INFO] 正在预处理参考图：{path_str}"));
            let p_clone = path_str.clone();
            let prepared = tokio::task::spawn_blocking(move || {
                image_prep::prepare_img2img(Path::new(&p_clone), max_px, max_edge, 64)
            })
            .await
            .map_err(|e| format!("图像预处理线程异常：{e}"))??;

            let uploaded = tokio::select! {
                _ = cancel.cancelled() => return Err("已取消。".into()),
                res = client.upload_image(prepared.png_bytes) => res?,
            };
            emit_log(format!(
                "[INFO] 参考图已就绪：{uploaded}（输出 {}×{}，对齐 {}×{}，重绘强度 {:.2}）",
                prepared.plan.width,
                prepared.plan.height,
                prepared.plan.padded_width,
                prepared.plan.padded_height,
                i2i_denoise
            ));
            prepared_i2i.push(Some(Img2ImgInput {
                uploaded_path: uploaded,
                output_width: prepared.plan.width,
                output_height: prepared.plan.height,
                needs_crop: prepared.plan.needs_crop,
                denoise: i2i_denoise,
            }));
        }
    }

    // 若勾选了临时 LoRA 队列，则展开为 (工作流, 附加 LoRA) 列表
    let clean_queued_loras: Vec<String> = req
        .queued_loras
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let effective_workflows: Vec<WorkflowApiConfig> = if clean_queued_loras.is_empty() {
        workflows
    } else {
        let mut expanded = Vec::new();
        for wf in &workflows {
            for lora_name in &clean_queued_loras {
                let mut clone = wf.clone();
                let profile = settings
                    .lora_profiles
                    .iter()
                    .find(|p| p.lora_name.trim().eq_ignore_ascii_case(lora_name));
                let (sm, sc) = match profile {
                    Some(p) => (p.default_strength_model, p.default_strength_clip),
                    None => {
                        let s = BatchSettings::default_lora_strength(lora_name);
                        (s, s)
                    }
                };
                if let Some(existing) = clone
                    .loras
                    .iter_mut()
                    .find(|l| l.lora_name.trim().eq_ignore_ascii_case(lora_name))
                {
                    existing.enabled = true;
                } else {
                    clone.loras.push(LoraConfigItem {
                        enabled: true,
                        lora_name: lora_name.clone(),
                        strength_model: sm,
                        strength_clip: sc,
                    });
                }
                clone.name = format!("{} + {}", wf.name, lora_name);
                expanded.push(clone);
            }
        }
        expanded
    };

    let trigger_lookup = settings.build_trigger_lookup();
    let total_tasks = effective_workflows
        .len()
        .saturating_mul(prompts.len())
        .saturating_mul(count_per_prompt)
        .saturating_mul(prepared_i2i.len());

    let err_logger = emit_log.clone();
    let monitor = ComfyProgressMonitor::new(
        client.clone(),
        total_tasks,
        emit_progress.clone(),
        Arc::new(move |wf, reason| {
            err_logger(format!("[ERROR] [{wf}] 执行失败：{reason}"));
        }),
    );
    monitor.start().await;

    // 预生成种子表，使种子锁定语义与循环顺序解耦：
    // - fixed_seed：全部任务共用同一个固定种子
    // - global_lock_seed：同一批次（round_idx）内全部提示词与工作流共用同一个种子
    // - lock_seed：同条提示词的同一批次跨原图/工作流/LoRA 共用同一个种子
    // - 均未开启：每次提交独立随机
    let round_seeds: Vec<i64> = (0..count_per_prompt)
        .map(|_| req.fixed_seed.unwrap_or_else(random_seed))
        .collect();
    let prompt_seeds: Vec<Vec<i64>> = (0..prompts.len())
        .map(|_| {
            (0..count_per_prompt)
                .map(|r| {
                    if let Some(fs) = req.fixed_seed {
                        fs
                    } else if req.global_lock_seed {
                        round_seeds[r]
                    } else {
                        random_seed()
                    }
                })
                .collect()
        })
        .collect();

    let mut submitted = 0usize;
    let mut submit_failed = 0usize;

    // 方案 A（模型优先）：工作流 -> LoRA 队列 -> 提示词组 -> 原图队列 -> 画图批次
    'outer: for wf in &effective_workflows {
        for (p_idx, prompt) in prompts.iter().enumerate() {
            for i2i in &prepared_i2i {
                for (round_idx, &locked_seed) in
                    prompt_seeds[p_idx].iter().enumerate().take(count_per_prompt)
                {
                    if cancel.is_cancelled() {
                        break 'outer;
                    }

                    let current_seed = if let Some(fs) = req.fixed_seed {
                        fs
                    } else if req.global_lock_seed || req.lock_seed {
                        locked_seed
                    } else {
                        random_seed()
                    };

                    let json_payload = build_workflow_json(
                        wf,
                        &trigger_lookup,
                        prompt,
                        &req.negative_prompt,
                        &req.date_suffix,
                        current_seed,
                        i2i.as_ref(),
                    );

                    let submit_fut = client.submit(json_payload);
                    tokio::pin!(submit_fut);
                    let res = tokio::select! {
                        biased;
                        r = &mut submit_fut => r,
                        _ = cancel.cancelled() => {
                            // 给已在途的提交留极短宽限以捕获 prompt_id，便于后续 delete_pending 撤销
                            if let Ok(r) = tokio::time::timeout(
                                std::time::Duration::from_millis(300),
                                &mut submit_fut,
                            )
                            .await
                            {
                                if r.is_ok() {
                                    submitted += 1;
                                    if let Some(pid) = r.prompt_id {
                                        monitor.track_prompt(pid, wf.name.clone());
                                    }
                                }
                            }
                            break 'outer;
                        }
                    };
                    if res.is_ok() {
                        submitted += 1;
                        if let Some(pid) = res.prompt_id {
                            monitor.track_prompt(pid, wf.name.clone());
                        }
                        emit_log(format!(
                            "[OK] 已提交 ({submitted}/{total_tasks}) · {} · 提示词 #{} 第 {} 张 · Seed {}",
                            wf.name,
                            p_idx + 1,
                            round_idx + 1,
                            current_seed
                        ));
                    } else {
                        submit_failed += 1;
                        emit_log(format!(
                            "[ERROR] 提交失败 · {}：{}",
                            wf.name,
                            res.message.unwrap_or_else(|| "未知错误".into())
                        ));
                    }
                }
            }
        }
    }

    monitor.complete_submission();

    let final_snap = monitor.wait_for_completion(&cancel).await;
    let cancelled = cancel.is_cancelled();

    if cancelled {
        let pending = monitor.get_pending_prompt_ids();
        emit_log(format!(
            "[WARN] 正在中止：移除 {} 个排队任务并中断当前生成……",
            pending.len()
        ));
        let _ = client.delete_pending(&pending).await;
        let _ = client.interrupt().await;
    }

    monitor.stop();

    let total_failed = submit_failed + final_snap.failed;
    let message = if cancelled {
        format!(
            "已中止：完成 {}，失败 {}，已提交 {}",
            final_snap.completed, total_failed, submitted
        )
    } else {
        format!(
            "批量提交完成：完成 {}/{}，失败 {}",
            final_snap.completed, submitted, total_failed
        )
    };
    emit_log(format!("[DONE] {message}"));

    Ok(BatchRunSummary {
        submitted,
        completed: final_snap.completed,
        failed: total_failed,
        cancelled,
        message,
    })
}
