use reqwest::{multipart, Client};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::Duration;
use url::Url;

pub const DEFAULT_CLIENT_ID: &str = "DrawBench";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ComfySubmitStatus {
    Ok,
    Unreachable,
    Rejected,
    HttpError,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComfySubmitResult {
    pub status: ComfySubmitStatus,
    pub prompt_id: Option<String>,
    pub message: Option<String>,
}

impl ComfySubmitResult {
    pub fn is_ok(&self) -> bool {
        self.status == ComfySubmitStatus::Ok
    }
}

#[derive(Debug, Clone)]
pub enum HistoryStatus {
    Pending,
    Completed,
    Failed(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComfyQueueStatus {
    pub running: usize,
    pub pending: usize,
    pub reachable: bool,
}

#[derive(Clone)]
pub struct ComfyClient {
    base_url: String,
    client_id: String,
    http: Client,
}

impl ComfyClient {
    pub fn new(base_url: &str, client_id: Option<&str>) -> Self {
        let http = Client::builder()
            .pool_idle_timeout(Duration::from_secs(600))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_else(|_| Client::new());

        Self {
            base_url: Self::normalize(base_url),
            client_id: client_id
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or(DEFAULT_CLIENT_ID)
                .to_string(),
            http,
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    pub fn normalize(base_url: &str) -> String {
        let mut raw = base_url.trim().to_string();
        if raw.is_empty() {
            return "http://127.0.0.1:8188".to_string();
        }
        let lower = raw.to_ascii_lowercase();
        if !lower.starts_with("http://") && !lower.starts_with("https://") {
            raw = format!("http://{raw}");
        }
        if let Ok(mut parsed) = Url::parse(&raw) {
            if matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some() {
                parsed.set_query(None);
                parsed.set_fragment(None);
                let clean_path = parsed.path().trim_end_matches('/').to_string();
                parsed.set_path(&clean_path);
                return parsed.to_string().trim_end_matches('/').to_string();
            }
        }
        raw.trim_end_matches('/').to_string()
    }

    pub fn build_ws_url(&self) -> Result<String, String> {
        let mut parsed = Url::parse(&self.base_url)
            .map_err(|e| format!("无效 ComfyUI 地址（{}）：{e}", self.base_url))?;
        let ws_scheme = if parsed.scheme().eq_ignore_ascii_case("https") {
            "wss"
        } else {
            "ws"
        };
        let _ = parsed.set_scheme(ws_scheme);
        let path = parsed.path().trim_end_matches('/');
        parsed.set_path(&format!("{path}/ws"));
        parsed.set_query(Some(&format!(
            "clientId={}",
            urlencoding::encode(&self.client_id)
        )));
        Ok(parsed.to_string())
    }

    pub fn build_stable_image_name(png_bytes: &[u8]) -> String {
        let hash = Sha256::digest(png_bytes);
        format!("drawbench_{}.png", hex::encode(&hash[..8]))
    }

    pub async fn submit(&self, workflow: Value) -> ComfySubmitResult {
        let payload = json!({
            "prompt": workflow,
            "client_id": self.client_id
        });
        let url = format!("{}/prompt", self.base_url);
        let resp = match self
            .http
            .post(&url)
            .timeout(Duration::from_secs(300))
            .json(&payload)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                let msg = if e.is_timeout() {
                    format!("连接 {} 超时", self.base_url)
                } else {
                    format!("连不上 ComfyUI（{}）：{e}", self.base_url)
                };
                return ComfySubmitResult {
                    status: ComfySubmitStatus::Unreachable,
                    prompt_id: None,
                    message: Some(msg),
                };
            }
        };

        let status_code = resp.status();
        let body = resp.text().await.unwrap_or_default();

        if !status_code.is_success() {
            return ComfySubmitResult {
                status: ComfySubmitStatus::Rejected,
                prompt_id: None,
                message: Some(describe_rejection(&body, status_code.as_u16())),
            };
        }

        let Ok(doc) = serde_json::from_str::<Value>(&body) else {
            return ComfySubmitResult {
                status: ComfySubmitStatus::HttpError,
                prompt_id: None,
                message: Some(format!("ComfyUI 返回的不是 JSON：{}", truncate(&body, 400))),
            };
        };

        if let Some(id) = doc.get("prompt_id").and_then(|v| v.as_str()) {
            if let Some(errors) = doc.get("node_errors").and_then(|v| v.as_object()) {
                if !errors.is_empty() {
                    return ComfySubmitResult {
                        status: ComfySubmitStatus::Rejected,
                        prompt_id: Some(id.to_string()),
                        message: Some(format!("工作流校验有节点报错：{}", Value::Object(errors.clone()))),
                    };
                }
            }
            return ComfySubmitResult {
                status: ComfySubmitStatus::Ok,
                prompt_id: Some(id.to_string()),
                message: None,
            };
        }

        ComfySubmitResult {
            status: ComfySubmitStatus::HttpError,
            prompt_id: None,
            message: Some(format!("响应里没有 prompt_id：{}", truncate(&body, 400))),
        }
    }

    pub async fn upload_image(&self, png_bytes: Vec<u8>) -> Result<String, String> {
        if png_bytes.is_empty() {
            return Err("PNG 数据不能为空。".into());
        }
        let file_name = Self::build_stable_image_name(&png_bytes);
        if self.input_image_exists(&file_name).await {
            return Ok(file_name);
        }

        let part = multipart::Part::bytes(png_bytes)
            .file_name(file_name.clone())
            .mime_str("image/png")
            .map_err(|e| format!("构造上传表单失败：{e}"))?;
        let form = multipart::Form::new()
            .part("image", part)
            .text("type", "input")
            .text("overwrite", "true");

        let resp = self
            .http
            .post(format!("{}/upload/image", self.base_url))
            .timeout(Duration::from_secs(300))
            .multipart(form)
            .send()
            .await
            .map_err(|e| format!("ComfyUI 上传图片失败：{e}"))?;

        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!(
                "ComfyUI 上传图片失败（HTTP {}）：{}",
                status.as_u16(),
                truncate(&body, 400)
            ));
        }

        let doc: Value = serde_json::from_str(&body)
            .map_err(|e| format!("解析上传响应 JSON 失败：{e}"))?;
        let name = doc
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| format!("ComfyUI 上传响应中缺少 name 字段：{}", truncate(&body, 400)))?;
        let subfolder = doc
            .get("subfolder")
            .and_then(|v| v.as_str())
            .map(|s| s.replace('\\', "/").trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty());

        Ok(match subfolder {
            Some(sf) => format!("{sf}/{name}"),
            None => name.to_string(),
        })
    }

    async fn input_image_exists(&self, file_name: &str) -> bool {
        let url = format!(
            "{}/view?filename={}&type=input",
            self.base_url,
            urlencoding::encode(file_name)
        );
        let Ok(resp) = self
            .http
            .head(url)
            .timeout(Duration::from_secs(8))
            .send()
            .await
        else {
            return false;
        };
        if !resp.status().is_success() {
            return false;
        }
        resp.headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|ct| ct.to_ascii_lowercase().starts_with("image/"))
            .unwrap_or(true)
    }

    pub async fn interrupt(&self) -> bool {
        self.http
            .post(format!("{}/interrupt", self.base_url))
            .timeout(Duration::from_secs(8))
            .send()
            .await
            .map(|r| r.status().is_success())
            .unwrap_or(false)
    }

    pub async fn delete_pending(&self, prompt_ids: &[String]) -> bool {
        let list: Vec<&String> = prompt_ids.iter().filter(|id| !id.trim().is_empty()).collect();
        if list.is_empty() {
            return true;
        }
        self.http
            .post(format!("{}/queue", self.base_url))
            .timeout(Duration::from_secs(8))
            .json(&json!({ "delete": list }))
            .send()
            .await
            .map(|r| r.status().is_success())
            .unwrap_or(false)
    }

    pub async fn check_history(&self, prompt_id: &str) -> HistoryStatus {
        let url = format!(
            "{}/history/{}",
            self.base_url,
            urlencoding::encode(prompt_id)
        );
        let Ok(resp) = self
            .http
            .get(url)
            .timeout(Duration::from_secs(8))
            .send()
            .await
        else {
            return HistoryStatus::Pending;
        };
        if !resp.status().is_success() {
            return HistoryStatus::Pending;
        }
        let Ok(doc) = resp.json::<Value>().await else {
            return HistoryStatus::Pending;
        };
        let Some(entry) = doc.get(prompt_id) else {
            return HistoryStatus::Pending;
        };

        if let Some(status) = entry.get("status").and_then(|v| v.as_object()) {
            let status_str = status
                .get("status_str")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let completed = status.get("completed").and_then(|v| v.as_bool());
            if status_str.eq_ignore_ascii_case("error") || completed == Some(false) {
                let reason = extract_history_error(status).unwrap_or_else(|| {
                    if status_str.eq_ignore_ascii_case("error") {
                        "ComfyUI 执行出错".into()
                    } else {
                        "执行未完成或已被中断".into()
                    }
                });
                return HistoryStatus::Failed(reason);
            }
        }
        HistoryStatus::Completed
    }

    pub async fn get_queue(&self) -> ComfyQueueStatus {
        let Ok(resp) = self
            .http
            .get(format!("{}/queue", self.base_url))
            .timeout(Duration::from_secs(8))
            .send()
            .await
        else {
            return ComfyQueueStatus {
                running: 0,
                pending: 0,
                reachable: false,
            };
        };
        if !resp.status().is_success() {
            return ComfyQueueStatus {
                running: 0,
                pending: 0,
                reachable: false,
            };
        }
        let Ok(doc) = resp.json::<Value>().await else {
            return ComfyQueueStatus {
                running: 0,
                pending: 0,
                reachable: false,
            };
        };
        let count = |key: &str| {
            doc.get(key)
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .unwrap_or(0)
        };
        ComfyQueueStatus {
            running: count("queue_running"),
            pending: count("queue_pending"),
            reachable: true,
        }
    }
}

fn extract_history_error(status: &serde_json::Map<String, Value>) -> Option<String> {
    let msgs = status.get("messages")?.as_array()?;
    for item in msgs {
        let Some(pair) = item.as_array() else { continue };
        let kind = pair.first().and_then(|v| v.as_str()).unwrap_or("");
        if kind == "execution_error" {
            if let Some(obj) = pair.get(1).and_then(|v| v.as_object()) {
                let node_type = obj.get("node_type").and_then(|v| v.as_str()).unwrap_or("节点");
                let err = obj
                    .get("exception_message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("执行出错")
                    .trim();
                return Some(format!("{node_type}: {err}"));
            }
        } else if kind == "execution_interrupted" {
            return Some("已被中断".into());
        }
    }
    None
}

fn describe_rejection(body: &str, status_code: u16) -> String {
    if let Ok(doc) = serde_json::from_str::<Value>(body) {
        let mut node_details = Vec::new();
        if let Some(node_errs) = doc.get("node_errors").and_then(|v| v.as_object()) {
            for (_node_id, info) in node_errs.iter().take(3) {
                let cls = info
                    .get("class_type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("节点");
                if let Some(errs) = info.get("errors").and_then(|v| v.as_array()) {
                    for e in errs.iter().take(2) {
                        let m = e.get("message").and_then(|v| v.as_str()).unwrap_or("");
                        let d = e.get("details").and_then(|v| v.as_str()).unwrap_or("");
                        if !d.is_empty() {
                            node_details.push(format!("{cls}: {m} ({d})"));
                        } else if !m.is_empty() {
                            node_details.push(format!("{cls}: {m}"));
                        }
                    }
                }
            }
        }
        let node_suffix = if node_details.is_empty() {
            String::new()
        } else {
            format!(" — {}", node_details.join("; "))
        };

        if let Some(error) = doc.get("error") {
            if let Some(obj) = error.as_object() {
                if let Some(msg) = obj.get("message").and_then(|v| v.as_str()) {
                    let details = obj
                        .get("details")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .map(|d| format!("（{d}）"))
                        .unwrap_or_default();
                    return format!("ComfyUI 拒绝了请求：{msg}{details}{node_suffix}");
                }
            } else if let Some(msg) = error.as_str() {
                return format!("ComfyUI 拒绝了请求：{msg}{node_suffix}");
            }
        }
        if !node_suffix.is_empty() {
            return format!("ComfyUI 校验失败{node_suffix}");
        }
    }
    format!("ComfyUI 返回 HTTP {status_code}：{}", truncate(body, 400))
}

fn truncate(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}
