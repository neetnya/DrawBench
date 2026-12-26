use crate::core::comfy::{ComfyClient, HistoryStatus};
use futures_util::StreamExt;
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchProgressSnapshot {
    pub completed: usize,
    pub failed: usize,
    pub total: usize,
    pub current_workflow: String,
    pub current_step: i32,
    pub max_step: i32,
    pub web_socket_connected: bool,
    pub overall_percent: f64,
}

struct MonitorInner {
    tracked: HashMap<String, String>,
    tracked_order: Vec<String>,
    poll_cursor: usize,
    completed: HashSet<String>,
    failed: HashSet<String>,
    pre_finished: HashSet<String>,
    pre_failed: HashMap<String, String>,
    expected_total: usize,
    submission_closed: bool,
    ws_connected: bool,
    active_prompt_id: Option<String>,
    current_step: i32,
    max_step: i32,
}

pub struct ComfyProgressMonitor {
    client: ComfyClient,
    inner: Arc<Mutex<MonitorInner>>,
    done_notify: Arc<Notify>,
    cancel: CancellationToken,
    on_progress: Arc<dyn Fn(BatchProgressSnapshot) + Send + Sync>,
    on_error: Arc<dyn Fn(String, String) + Send + Sync>,
}

impl ComfyProgressMonitor {
    pub fn new(
        client: ComfyClient,
        expected_total: usize,
        on_progress: Arc<dyn Fn(BatchProgressSnapshot) + Send + Sync>,
        on_error: Arc<dyn Fn(String, String) + Send + Sync>,
    ) -> Arc<Self> {
        Arc::new(Self {
            client,
            inner: Arc::new(Mutex::new(MonitorInner {
                tracked: HashMap::new(),
                tracked_order: Vec::new(),
                poll_cursor: 0,
                completed: HashSet::new(),
                failed: HashSet::new(),
                pre_finished: HashSet::new(),
                pre_failed: HashMap::new(),
                expected_total,
                submission_closed: false,
                ws_connected: false,
                active_prompt_id: None,
                current_step: 0,
                max_step: 0,
            })),
            done_notify: Arc::new(Notify::new()),
            cancel: CancellationToken::new(),
            on_progress,
            on_error,
        })
    }

    pub async fn start(self: &Arc<Self>) {
        // 尝试连接 WebSocket（连不上则自动降级为 /history 轮询）
        if let Ok(ws_url) = self.client.build_ws_url() {
            let connect_res = tokio::time::timeout(
                Duration::from_secs(5),
                tokio_tungstenite::connect_async(&ws_url),
            )
            .await;

            if let Ok(Ok((ws_stream, _))) = connect_res {
                self.inner.lock().ws_connected = true;
                let me = self.clone();
                let cancel = self.cancel.clone();
                tokio::spawn(async move {
                    let (_, mut read) = ws_stream.split();
                    loop {
                        tokio::select! {
                            _ = cancel.cancelled() => break,
                            msg = read.next() => {
                                match msg {
                                    Some(Ok(Message::Text(txt))) => me.handle_ws_message(&txt),
                                    Some(Ok(Message::Close(_))) | None => {
                                        me.inner.lock().ws_connected = false;
                                        break;
                                    }
                                    Some(Err(_)) => {
                                        me.inner.lock().ws_connected = false;
                                        break;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                });
            }
        }

        // 启动 2.5s /history 兜底核对循环（按提交顺序轮转，防止部分任务饥饿）
        let me = self.clone();
        let cancel = self.cancel.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = cancel.cancelled() => break,
                    _ = tokio::time::sleep(Duration::from_millis(2500)) => {
                        if me.is_all_done() {
                            me.done_notify.notify_waiters();
                            break;
                        }
                        let batch = me.next_poll_batch(4);
                        if batch.is_empty() {
                            me.check_all_done();
                            continue;
                        }
                        for id in batch {
                            if cancel.is_cancelled() {
                                return;
                            }
                            match me.client.check_history(&id).await {
                                HistoryStatus::Completed => me.mark_completed(&id),
                                HistoryStatus::Failed(reason) => me.mark_failed(&id, reason),
                                HistoryStatus::Pending => {}
                            }
                        }
                    }
                }
            }
        });

        self.emit_snapshot();
    }

    pub fn track_prompt(&self, prompt_id: String, workflow_name: String) {
        if prompt_id.trim().is_empty() {
            return;
        }
        let (early_done, early_err) = {
            let mut g = self.inner.lock();
            if !g.tracked.contains_key(&prompt_id) {
                g.tracked_order.push(prompt_id.clone());
            }
            g.tracked.insert(prompt_id.clone(), workflow_name.clone());

            if let Some(reason) = g.pre_failed.remove(&prompt_id) {
                g.pre_finished.remove(&prompt_id);
                g.failed.insert(prompt_id);
                (true, Some((workflow_name, reason)))
            } else if g.pre_finished.remove(&prompt_id) {
                g.completed.insert(prompt_id);
                (true, None)
            } else {
                (false, None)
            }
        };
        if let Some((wf, reason)) = early_err {
            (self.on_error)(wf, reason);
        }
        if early_done {
            self.check_all_done();
        }
        self.emit_snapshot();
    }

    pub fn complete_submission(&self) {
        {
            let mut g = self.inner.lock();
            g.submission_closed = true;
            g.expected_total = g.tracked.len();
            g.pre_finished.clear();
            g.pre_failed.clear();
        }
        self.check_all_done();
        self.emit_snapshot();
    }

    pub fn get_pending_prompt_ids(&self) -> Vec<String> {
        let g = self.inner.lock();
        g.tracked_order
            .iter()
            .filter(|id| !g.completed.contains(*id) && !g.failed.contains(*id))
            .cloned()
            .collect()
    }

    fn next_poll_batch(&self, max_count: usize) -> Vec<String> {
        let mut g = self.inner.lock();
        let pending: Vec<String> = g
            .tracked_order
            .iter()
            .filter(|id| !g.completed.contains(*id) && !g.failed.contains(*id))
            .cloned()
            .collect();
        if pending.is_empty() {
            g.poll_cursor = 0;
            return Vec::new();
        }
        let len = pending.len();
        let start = g.poll_cursor % len;
        let take = max_count.min(len);
        let mut out = Vec::with_capacity(take);
        for i in 0..take {
            out.push(pending[(start + i) % len].clone());
        }
        g.poll_cursor = (start + take) % len;
        out
    }

    pub fn stop(&self) {
        self.cancel.cancel();
        self.done_notify.notify_waiters();
    }
}

impl Drop for ComfyProgressMonitor {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.done_notify.notify_waiters();
    }
}

impl ComfyProgressMonitor {

    pub async fn wait_for_completion(&self, external_cancel: &CancellationToken) -> BatchProgressSnapshot {
        loop {
            // 先注册并启用 Notify 再检查 is_all_done()，避免漏唤醒死锁
            let notified = self.done_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.is_all_done() {
                break;
            }
            tokio::select! {
                _ = external_cancel.cancelled() => break,
                _ = self.cancel.cancelled() => break,
                _ = &mut notified => {}
            }
        }
        self.build_snapshot()
    }

    fn handle_ws_message(&self, json_str: &str) {
        let Ok(root) = serde_json::from_str::<Value>(json_str) else {
            return;
        };
        let Some(msg_type) = root.get("type").and_then(|v| v.as_str()) else {
            return;
        };
        let Some(data) = root.get("data").and_then(|v| v.as_object()) else {
            return;
        };
        let prompt_id = data.get("prompt_id").and_then(|v| v.as_str());

        match msg_type {
            "execution_start" => {
                if let Some(pid) = prompt_id.filter(|s| !s.is_empty()) {
                    let mut g = self.inner.lock();
                    if g.submission_closed && !g.tracked.contains_key(pid) {
                        return;
                    }
                    g.active_prompt_id = Some(pid.to_string());
                    g.current_step = 0;
                    g.max_step = 0;
                    drop(g);
                    self.emit_snapshot();
                }
            }
            "executing" => {
                let node = data.get("node").and_then(|v| v.as_str());
                if node.map(|s| s.is_empty()).unwrap_or(true) {
                    if let Some(pid) = prompt_id.filter(|s| !s.is_empty()) {
                        self.mark_completed(pid);
                    }
                } else if let Some(pid) = prompt_id.filter(|s| !s.is_empty()) {
                    let mut g = self.inner.lock();
                    if g.submission_closed && !g.tracked.contains_key(pid) {
                        return;
                    }
                    if g.active_prompt_id.as_deref() != Some(pid) {
                        g.active_prompt_id = Some(pid.to_string());
                        g.current_step = 0;
                        g.max_step = 0;
                    }
                    drop(g);
                    self.emit_snapshot();
                }
            }
            "progress" => {
                let val = data.get("value").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                let max = data.get("max").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                {
                    let mut g = self.inner.lock();
                    if let Some(pid) = prompt_id.filter(|s| !s.is_empty()) {
                        if g.submission_closed && !g.tracked.contains_key(pid) {
                            return;
                        }
                        g.active_prompt_id = Some(pid.to_string());
                    } else if let Some(active) = g.active_prompt_id.as_deref() {
                        if g.submission_closed && !g.tracked.contains_key(active) {
                            return;
                        }
                    }
                    g.current_step = val;
                    g.max_step = max;
                }
                self.emit_snapshot();
            }
            "execution_error" => {
                if let Some(pid) = prompt_id.filter(|s| !s.is_empty()) {
                    let node_type = data.get("node_type").and_then(|v| v.as_str()).unwrap_or("节点");
                    let err_msg = data
                        .get("exception_message")
                        .and_then(|v| v.as_str())
                        .unwrap_or("执行出错");
                    self.mark_failed(pid, format!("{node_type}: {}", err_msg.trim()));
                }
            }
            "execution_interrupted" => {
                if let Some(pid) = prompt_id.filter(|s| !s.is_empty()) {
                    self.mark_failed(pid, "已被中断".into());
                }
            }
            _ => {}
        }
    }

    fn mark_completed(&self, prompt_id: &str) {
        let changed = {
            let mut g = self.inner.lock();
            let ch = if g.tracked.contains_key(prompt_id) {
                if !g.failed.contains(prompt_id) {
                    g.completed.insert(prompt_id.to_string())
                } else {
                    false
                }
            } else if !g.submission_closed {
                g.pre_finished.insert(prompt_id.to_string());
                false
            } else {
                false
            };
            if g.active_prompt_id.as_deref() == Some(prompt_id) {
                g.current_step = 0;
                g.max_step = 0;
            }
            ch
        };
        if changed {
            self.check_all_done();
            self.emit_snapshot();
        }
    }

    fn mark_failed(&self, prompt_id: &str, reason: String) {
        let (changed, wf_name) = {
            let mut g = self.inner.lock();
            let (ch, wf) = if let Some(name) = g.tracked.get(prompt_id).cloned() {
                g.completed.remove(prompt_id);
                (g.failed.insert(prompt_id.to_string()), name)
            } else if !g.submission_closed {
                g.pre_finished.remove(prompt_id);
                g.pre_failed.insert(prompt_id.to_string(), reason.clone());
                (false, String::new())
            } else {
                (false, String::new())
            };
            if g.active_prompt_id.as_deref() == Some(prompt_id) {
                g.current_step = 0;
                g.max_step = 0;
            }
            (ch, wf)
        };
        if changed {
            (self.on_error)(wf_name, reason);
            self.check_all_done();
            self.emit_snapshot();
        }
    }

    fn is_all_done(&self) -> bool {
        let g = self.inner.lock();
        g.submission_closed && (g.completed.len() + g.failed.len() >= g.tracked.len())
    }

    fn check_all_done(&self) {
        if self.is_all_done() {
            self.done_notify.notify_waiters();
        }
    }

    pub fn build_snapshot(&self) -> BatchProgressSnapshot {
        let g = self.inner.lock();
        let current_workflow = g
            .active_prompt_id
            .as_ref()
            .and_then(|id| g.tracked.get(id))
            .cloned()
            .unwrap_or_default();
        let total = if g.submission_closed {
            g.tracked.len()
        } else {
            g.expected_total.max(g.tracked.len())
        };
        let finished = g.completed.len() + g.failed.len();
        let overall_percent = if total == 0 {
            0.0
        } else {
            let step_frac = if g.max_step > 0 {
                (g.current_step as f64 / g.max_step as f64).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (((finished as f64 + step_frac) / total as f64) * 100.0).clamp(0.0, 100.0)
        };

        BatchProgressSnapshot {
            completed: g.completed.len(),
            failed: g.failed.len(),
            total,
            current_workflow,
            current_step: g.current_step,
            max_step: g.max_step,
            web_socket_connected: g.ws_connected,
            overall_percent,
        }
    }

    fn emit_snapshot(&self) {
        (self.on_progress)(self.build_snapshot());
    }
}
