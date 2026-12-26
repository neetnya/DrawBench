use crate::core::comfy::{ComfyClient, ComfyQueueStatus};
use crate::core::image_prep::{self, ImageInputInfo};
use crate::core::paths::{open_dir_in_explorer, AppPaths};
use crate::core::scanner::{scan_images, ScanOptions, TAGGABLE_EXTS};
use crate::core::settings::SettingsStore;
use crate::modules::batch::builder::{import_from_json, import_from_json_file};
use crate::modules::batch::models::{
    filter_loras_by_architecture, BatchSettings, WorkflowApiConfig, WorkflowLoaderMode,
};
use crate::modules::batch::object_info::{fetch_catalog, fetch_lora_options, ObjectInfoResponse};
use crate::modules::batch::runner::{run_batch, BatchRunRequest, BatchRunSummary};
use crate::modules::collage::engine::{run_collage_blocking, scan_model_dirs};
use crate::modules::collage::models::{CollageRunRequest, CollageSettings, CollageSummary};
use crate::modules::gacha::engine::{get_combo_catalog, roll as gacha_roll};
use crate::modules::gacha::models::{GachaComboCatalog, GachaOptions, GachaRunOutcome};
use crate::modules::metadata::models::{
    ImageTagInfo, PositiveTxtExportItem, PositiveTxtExportSummary,
};
use crate::modules::metadata::{export_positive_txts, inspect_image, scan_folder_metadata};
use crate::modules::quicksearch::{
    build_address, is_valid_template, is_web_address, QuickSearchSettings,
};
use crate::modules::tagger::catalog::{guess_model_sources, scan_models};
use crate::modules::tagger::models::{
    ModelInfo, SavedRecord, TaggerOptions, TaggerSettings,
};
use crate::modules::tagger::lora::{
    commit_lora_captions, format_anima_tag, scan_lora_folder, LoraCaptionSaveItem,
    LoraImageCaption, LoraSaveSummary,
};
use crate::modules::tagger::onnx::ExecutionDevice;
use crate::modules::tagger::results::ResultWriter;
use crate::modules::tagger::runner::{run_batch_blocking, PauseFlag};
use crate::modules::tagger::vocabulary::{format_copy, restore_hits, TagVocabulary};
use crate::modules::{batch, collage, gacha, tagger};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;
use tauri::{AppHandle, Emitter, State};
use tokio_util::sync::CancellationToken;

type VocabCacheMap = HashMap<PathBuf, (Option<SystemTime>, Arc<TagVocabulary>)>;

fn load_vocab_cached(csv_path: &Path) -> Option<Arc<TagVocabulary>> {
    static CACHE: OnceLock<Mutex<VocabCacheMap>> = OnceLock::new();
    let mtime = std::fs::metadata(csv_path).ok().and_then(|m| m.modified().ok());
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    {
        let g = cache.lock();
        if let Some((cached_mtime, vocab)) = g.get(csv_path) {
            if *cached_mtime == mtime {
                return Some(vocab.clone());
            }
        }
    }
    let loaded = Arc::new(TagVocabulary::load(csv_path).ok()?);
    cache
        .lock()
        .insert(csv_path.to_path_buf(), (mtime, loaded.clone()));
    Some(loaded)
}

struct SlotGuard<'a, T> {
    slot: &'a Mutex<Option<T>>,
}

impl<'a, T> SlotGuard<'a, T> {
    fn try_acquire(slot: &'a Mutex<Option<T>>, value: T) -> Option<Self> {
        let mut g = slot.lock();
        if g.is_some() {
            return None;
        }
        *g = Some(value);
        Some(Self { slot })
    }
}

impl<T> Drop for SlotGuard<'_, T> {
    fn drop(&mut self) {
        *self.slot.lock() = None;
    }
}

fn same_canonical_path(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()),
    }
}

pub struct AppState {
    pub paths: AppPaths,
    pub settings: SettingsStore,
    pub tagger_writer: Arc<ResultWriter>,
    pub batch_cancel: Mutex<Option<CancellationToken>>,
    pub tagger_cancel: Mutex<Option<Arc<AtomicBool>>>,
    pub tagger_pause: Mutex<Option<Arc<PauseFlag>>>,
    pub collage_cancel: Mutex<Option<Arc<AtomicBool>>>,
}

impl AppState {
    pub fn new(paths: AppPaths) -> Self {
        let settings = SettingsStore::open(paths.settings_path.clone());
        let tagger_writer = Arc::new(ResultWriter::new(paths.tagger_csv_path.clone()));
        Self {
            paths,
            settings,
            tagger_writer,
            batch_cancel: Mutex::new(None),
            tagger_cancel: Mutex::new(None),
            tagger_pause: Mutex::new(None),
            collage_cancel: Mutex::new(None),
        }
    }
}

// =========================================================================
// App / Paths / Explorer
// =========================================================================

#[tauri::command]
pub fn get_app_paths(state: State<'_, AppState>) -> AppPaths {
    state.paths.clone()
}

#[tauri::command]
pub fn open_directory(path: String) -> Result<(), String> {
    open_dir_in_explorer(Path::new(&path))
}

#[tauri::command]
pub fn open_web_url(url: String) -> Result<(), String> {
    if !is_web_address(&url) {
        return Err(format!("无效网址：{url}"));
    }
    tauri_plugin_opener::open_url(&url, None::<&str>)
        .map_err(|e| format!("无法打开默认浏览器：{e}"))
}

// =========================================================================
// Batch Module
// =========================================================================

#[tauri::command]
pub fn batch_get_settings(state: State<'_, AppState>) -> BatchSettings {
    let mut s = state
        .settings
        .get::<BatchSettings>(batch::MODULE_ID)
        .unwrap_or_default();
    s.normalize();
    s
}

#[tauri::command]
pub fn batch_save_settings(
    state: State<'_, AppState>,
    mut settings: BatchSettings,
) -> Result<BatchSettings, String> {
    settings.normalize();
    state.settings.set(batch::MODULE_ID, &settings)?;
    Ok(settings)
}

#[tauri::command]
pub async fn batch_probe_comfy(base_url: String) -> ComfyQueueStatus {
    let client = ComfyClient::new(&base_url, None);
    client.get_queue().await
}

#[tauri::command]
pub async fn batch_fetch_object_info(base_url: String) -> ObjectInfoResponse {
    fetch_catalog(&base_url).await
}

#[tauri::command]
pub async fn batch_fetch_loras(
    base_url: String,
    mode: WorkflowLoaderMode,
) -> Result<Vec<String>, String> {
    let model_only = mode == WorkflowLoaderMode::UnetSplit;
    let raw = fetch_lora_options(&base_url, model_only).await?;
    Ok(filter_loras_by_architecture(&raw, mode))
}

#[tauri::command]
pub fn batch_import_workflow_file(path: String) -> Result<WorkflowApiConfig, String> {
    import_from_json_file(Path::new(&path))
}

#[tauri::command]
pub fn batch_import_workflow_json(
    json_text: String,
    default_name: String,
) -> Result<WorkflowApiConfig, String> {
    import_from_json(&json_text, &default_name)
}

#[tauri::command]
pub fn batch_read_image_info(path: String) -> Result<ImageInputInfo, String> {
    image_prep::read_info(Path::new(&path))
}

#[tauri::command]
pub async fn batch_start(
    app: AppHandle,
    state: State<'_, AppState>,
    request: BatchRunRequest,
) -> Result<BatchRunSummary, String> {
    let cancel = CancellationToken::new();
    let _guard = SlotGuard::try_acquire(&state.batch_cancel, cancel.clone())
        .ok_or_else(|| "已有批量任务正在运行中。".to_string())?;

    let mut settings = state
        .settings
        .get::<BatchSettings>(batch::MODULE_ID)
        .unwrap_or_default();
    settings.normalize();

    let app_log = app.clone();
    let app_prog = app.clone();
    run_batch(
        request,
        settings,
        cancel,
        Arc::new(move |line| {
            let _ = app_log.emit("batch:log", line);
        }),
        Arc::new(move |snap| {
            let _ = app_prog.emit("batch:progress", snap);
        }),
    )
    .await
}

#[tauri::command]
pub fn batch_cancel(state: State<'_, AppState>) -> bool {
    if let Some(token) = state.batch_cancel.lock().as_ref() {
        token.cancel();
        return true;
    }
    false
}

// =========================================================================
// Gacha Module
// =========================================================================

#[tauri::command]
pub fn gacha_get_settings(state: State<'_, AppState>) -> GachaOptions {
    let mut opts = state
        .settings
        .get::<GachaOptions>(gacha::MODULE_ID)
        .unwrap_or_default();
    opts.ensure_presets();
    opts
}

#[tauri::command]
pub fn gacha_save_settings(
    state: State<'_, AppState>,
    mut options: GachaOptions,
) -> Result<GachaOptions, String> {
    options.ensure_presets();
    state.settings.set(gacha::MODULE_ID, &options)?;
    Ok(options)
}

#[tauri::command]
pub fn gacha_get_combos(state: State<'_, AppState>) -> GachaComboCatalog {
    get_combo_catalog(&state.paths.engine_dir)
}

#[tauri::command]
pub fn gacha_roll_prompts(
    state: State<'_, AppState>,
    options: GachaOptions,
) -> GachaRunOutcome {
    gacha_roll(&options, &state.paths.engine_dir)
}

// =========================================================================
// Metadata Module
// =========================================================================

#[tauri::command]
pub fn metadata_inspect_file(path: String) -> ImageTagInfo {
    inspect_image(Path::new(&path))
}

#[tauri::command]
pub async fn metadata_scan_folder(
    folder: String,
    recursive: bool,
) -> Result<Vec<ImageTagInfo>, String> {
    tokio::task::spawn_blocking(move || scan_folder_metadata(Path::new(&folder), recursive))
        .await
        .map_err(|e| format!("扫描目录失败：{e}"))
}

#[tauri::command]
pub async fn metadata_export_positive_txts(
    items: Vec<PositiveTxtExportItem>,
    overwrite: Option<bool>,
) -> Result<PositiveTxtExportSummary, String> {
    let should_overwrite = overwrite.unwrap_or(true);
    tokio::task::spawn_blocking(move || export_positive_txts(&items, should_overwrite))
        .await
        .map_err(|e| format!("导出同名 .txt 失败：{e}"))
}

// =========================================================================
// Tagger Module
// =========================================================================

#[tauri::command]
pub fn tagger_get_settings(state: State<'_, AppState>) -> TaggerSettings {
    state
        .settings
        .get::<TaggerSettings>(tagger::MODULE_ID)
        .unwrap_or_default()
}

#[tauri::command]
pub fn tagger_save_settings(
    state: State<'_, AppState>,
    settings: TaggerSettings,
) -> Result<(), String> {
    state.settings.set(tagger::MODULE_ID, &settings)
}

#[tauri::command]
pub fn tagger_scan_models(state: State<'_, AppState>) -> Vec<ModelInfo> {
    scan_models(&state.paths.models_dir)
}

#[tauri::command]
pub fn tagger_guess_model_sources(state: State<'_, AppState>) -> Vec<String> {
    guess_model_sources(&state.paths.app_dir)
}

#[tauri::command]
pub async fn tagger_import_models_from(
    state: State<'_, AppState>,
    source_dir: String,
) -> Result<usize, String> {
    let models_dir = state.paths.models_dir.clone();
    let src_dir = PathBuf::from(source_dir);
    tokio::task::spawn_blocking(move || {
        std::fs::create_dir_all(&models_dir)
            .map_err(|e| format!("创建 models 目录失败：{e}"))?;
        if same_canonical_path(&src_dir, &models_dir) {
            return Err("所选目录就是当前 models 目录，无需重复导入。".into());
        }
        let found = scan_models(&src_dir);
        if found.is_empty() {
            return Err("所选目录中没有成对的 .onnx + .csv 模型文件。".into());
        }
        let mut copied = 0usize;
        for m in found {
            let onnx_src = PathBuf::from(&m.onnx_path);
            let csv_src = PathBuf::from(&m.csv_path);
            let onnx_dst = models_dir.join(format!("{}.onnx", m.name));
            let csv_dst = models_dir.join(format!("{}.csv", m.name));
            if same_canonical_path(&onnx_src, &onnx_dst) || same_canonical_path(&csv_src, &csv_dst)
            {
                continue;
            }
            std::fs::copy(&onnx_src, &onnx_dst)
                .map_err(|e| format!("复制模型失败（{}）：{e}", m.name))?;
            std::fs::copy(&csv_src, &csv_dst)
                .map_err(|e| format!("复制词表失败（{}）：{e}", m.name))?;
            copied += 1;
        }
        Ok(copied)
    })
    .await
    .map_err(|e| format!("导入模型线程异常：{e}"))?
}

#[tauri::command]
pub fn tagger_scan_images(folder: String, recursive: bool) -> Vec<String> {
    scan_images(
        Path::new(&folder),
        &ScanOptions {
            recursive,
            extensions: TAGGABLE_EXTS,
            skip_underscore_dirs: false,
        },
    )
    .into_iter()
    .map(|p| p.to_string_lossy().to_string())
    .collect()
}

#[tauri::command]
pub fn tagger_get_history(state: State<'_, AppState>) -> Vec<SavedRecord> {
    state.tagger_writer.get_records()
}

#[tauri::command]
pub fn tagger_remove_history(state: State<'_, AppState>, path: String) -> Result<(), String> {
    state.tagger_writer.remove(Path::new(&path))
}

#[tauri::command]
pub fn tagger_clear_history(state: State<'_, AppState>) -> Result<(), String> {
    state.tagger_writer.clear()
}

#[tauri::command]
pub fn tagger_format_stored_tags(
    state: State<'_, AppState>,
    stored_text: String,
    model_name: Option<String>,
    options: TaggerOptions,
) -> String {
    let vocab = model_name.and_then(|name| {
        let models = scan_models(&state.paths.models_dir);
        let matched = models
            .into_iter()
            .find(|m| m.name.eq_ignore_ascii_case(name.trim()))?;
        load_vocab_cached(Path::new(&matched.csv_path))
    });
    let hits = restore_hits(&stored_text, vocab.as_deref());
    format_copy(&hits, &options)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaggerRunResponse {
    pub ok: usize,
    pub failed: usize,
    pub cancelled: bool,
    pub total_ms: u64,
    pub avg_infer_ms: u64,
    pub provider: String,
}

#[tauri::command]
pub async fn tagger_start(
    app: AppHandle,
    state: State<'_, AppState>,
    files: Vec<String>,
    model_name: String,
    threads: usize,
    device: Option<String>,
    options: TaggerOptions,
) -> Result<TaggerRunResponse, String> {
    if files.is_empty() {
        return Err("请先添加要反推的图片。".into());
    }

    let cancel = Arc::new(AtomicBool::new(false));
    let pause = Arc::new(PauseFlag::new());
    let _cancel_guard = SlotGuard::try_acquire(&state.tagger_cancel, cancel.clone())
        .ok_or_else(|| "反推任务正在运行中。".to_string())?;
    let _pause_guard = SlotGuard::try_acquire(&state.tagger_pause, pause.clone());

    let models = scan_models(&state.paths.models_dir);
    let model = models
        .into_iter()
        .find(|m| m.name.eq_ignore_ascii_case(&model_name))
        .ok_or_else(|| format!("找不到模型：{model_name}"))?;

    let writer = state.tagger_writer.clone();
    let paths_buf: Vec<PathBuf> = files.into_iter().map(PathBuf::from).collect();
    let onnx_path = PathBuf::from(&model.onnx_path);
    let csv_path = PathBuf::from(&model.csv_path);
    let app_emit = app.clone();
    let exec_device = ExecutionDevice::from_str_lossy(device.as_deref().unwrap_or("auto"));

    let result = tokio::task::spawn_blocking(move || {
        run_batch_blocking(
            &paths_buf,
            &onnx_path,
            &csv_path,
            threads.clamp(1, 16),
            exec_device,
            &options,
            Some(&writer),
            pause,
            cancel,
            |update| {
                let _ = app_emit.emit("tagger:item", update);
            },
        )
    })
    .await
    .map_err(|e| format!("反推线程异常：{e}"))?;

    let out = result?;
    Ok(TaggerRunResponse {
        ok: out.ok,
        failed: out.failed,
        cancelled: out.cancelled,
        total_ms: out.total_ms,
        avg_infer_ms: out.total_infer_ms / out.ok.max(1) as u64,
        provider: out.provider,
    })
}

#[tauri::command]
pub fn tagger_pause(state: State<'_, AppState>) {
    if let Some(p) = state.tagger_pause.lock().as_ref() {
        p.pause();
    }
}

#[tauri::command]
pub fn tagger_resume(state: State<'_, AppState>) {
    if let Some(p) = state.tagger_pause.lock().as_ref() {
        p.resume();
    }
}

#[tauri::command]
pub fn tagger_cancel(state: State<'_, AppState>) {
    if let Some(c) = state.tagger_cancel.lock().as_ref() {
        c.store(true, Ordering::Relaxed);
    }
    if let Some(p) = state.tagger_pause.lock().as_ref() {
        p.resume();
    }
}

#[tauri::command]
pub async fn tagger_lora_scan_folder(folder: String) -> Result<Vec<LoraImageCaption>, String> {
    tokio::task::spawn_blocking(move || scan_lora_folder(Path::new(&folder)))
        .await
        .map_err(|e| format!("扫描 LoRA 文件夹线程异常：{e}"))?
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn tagger_lora_run(
    app: AppHandle,
    state: State<'_, AppState>,
    files: Vec<String>,
    model_name: String,
    threads: usize,
    device: Option<String>,
    threshold: f64,
    character_threshold: f64,
) -> Result<TaggerRunResponse, String> {
    if files.is_empty() {
        return Err("当前文件夹内没有可反推的图片。".into());
    }

    let cancel = Arc::new(AtomicBool::new(false));
    let pause = Arc::new(PauseFlag::new());
    let _cancel_guard = SlotGuard::try_acquire(&state.tagger_cancel, cancel.clone())
        .ok_or_else(|| "已有反推任务正在运行中。".to_string())?;
    let _pause_guard = SlotGuard::try_acquire(&state.tagger_pause, pause.clone());

    let models = scan_models(&state.paths.models_dir);
    let model = models
        .into_iter()
        .find(|m| m.name.eq_ignore_ascii_case(&model_name))
        .ok_or_else(|| format!("找不到模型：{model_name}"))?;

    let paths_buf: Vec<PathBuf> = files.into_iter().map(PathBuf::from).collect();
    let onnx_path = PathBuf::from(&model.onnx_path);
    let csv_path = PathBuf::from(&model.csv_path);
    let app_emit = app.clone();
    let exec_device = ExecutionDevice::from_str_lossy(device.as_deref().unwrap_or("auto"));

    // Anima LoRA 训练格式统一由回调 format_anima_tag 处理（保留 score_* 下划线、不转义括号、不写 CSV）
    let options = TaggerOptions {
        threshold,
        character_threshold,
        replace_underscore: false,
        trailing_comma: false,
        escape_parens: false,
    };

    let result = tokio::task::spawn_blocking(move || {
        run_batch_blocking(
            &paths_buf,
            &onnx_path,
            &csv_path,
            threads.clamp(1, 16),
            exec_device,
            &options,
            None,
            pause,
            cancel,
            |mut update| {
                if update.state == "done" && !update.tags.is_empty() {
                    update.copy_text = update
                        .tags
                        .split(", ")
                        .map(format_anima_tag)
                        .filter(|t| !t.is_empty())
                        .collect::<Vec<_>>()
                        .join(", ");
                }
                let _ = app_emit.emit("tagger:lora-item", update);
            },
        )
    })
    .await
    .map_err(|e| format!("LoRA 反推线程异常：{e}"))?;

    let out = result?;
    Ok(TaggerRunResponse {
        ok: out.ok,
        failed: out.failed,
        cancelled: out.cancelled,
        total_ms: out.total_ms,
        avg_infer_ms: out.total_infer_ms / out.ok.max(1) as u64,
        provider: out.provider,
    })
}

#[tauri::command]
pub async fn tagger_lora_commit(
    items: Vec<LoraCaptionSaveItem>,
    removed_tags: Vec<String>,
    prefix: String,
) -> Result<LoraSaveSummary, String> {
    if items.is_empty() {
        return Err("没有可提交的图片打标结果。".into());
    }
    tokio::task::spawn_blocking(move || commit_lora_captions(&items, &removed_tags, &prefix))
        .await
        .map_err(|e| format!("写入 LoRA 标签线程异常：{e}"))
}

// =========================================================================
// Collage Module (Pure Rust, zero Python!)
// =========================================================================

#[tauri::command]
pub fn collage_get_settings(state: State<'_, AppState>) -> CollageSettings {
    state
        .settings
        .get::<CollageSettings>(collage::MODULE_ID)
        .unwrap_or_default()
}

#[tauri::command]
pub fn collage_save_settings(
    state: State<'_, AppState>,
    settings: CollageSettings,
) -> Result<(), String> {
    state.settings.set(collage::MODULE_ID, &settings)
}

#[tauri::command]
pub fn collage_scan_models(base_dir: String) -> Vec<String> {
    scan_model_dirs(Path::new(&base_dir))
}

#[tauri::command]
pub async fn collage_run(
    app: AppHandle,
    state: State<'_, AppState>,
    request: CollageRunRequest,
) -> Result<CollageSummary, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    let _guard = SlotGuard::try_acquire(&state.collage_cancel, cancel.clone())
        .ok_or_else(|| "拼图任务正在运行中。".to_string())?;

    let app_log = app.clone();
    let app_prog = app.clone();
    tokio::task::spawn_blocking(move || {
        run_collage_blocking(
            &request,
            cancel,
            |line| {
                let _ = app_log.emit("collage:log", line);
            },
            |prog| {
                let _ = app_prog.emit("collage:progress", prog);
            },
        )
    })
    .await
    .map_err(|e| format!("拼图线程异常：{e}"))?
}

#[tauri::command]
pub fn collage_cancel(state: State<'_, AppState>) {
    if let Some(c) = state.collage_cancel.lock().as_ref() {
        c.store(true, Ordering::Relaxed);
    }
}

// =========================================================================
// QuickSearch Module
// =========================================================================

#[tauri::command]
pub fn quicksearch_get_settings(state: State<'_, AppState>) -> QuickSearchSettings {
    QuickSearchSettings::load(&state.settings)
}

#[tauri::command]
pub fn quicksearch_save_settings(
    state: State<'_, AppState>,
    settings: QuickSearchSettings,
) -> Result<QuickSearchSettings, String> {
    for t in &settings.targets {
        if !t.template.trim().is_empty() && !is_valid_template(&t.template) {
            return Err(format!(
                "搜索地址「{}」无效：必须为 http(s) 网址且包含“搜索词”占位符。",
                t.name
            ));
        }
    }
    settings.save(&state.settings)?;
    Ok(QuickSearchSettings::load(&state.settings))
}

#[tauri::command]
pub fn quicksearch_open(template: String, query: String) -> Result<(), String> {
    let q = query.trim();
    if q.is_empty() {
        return Err("请输入搜索词。".into());
    }
    let addr = build_address(&template, q);
    open_web_url(addr)
}
