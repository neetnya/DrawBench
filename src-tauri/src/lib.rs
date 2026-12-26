pub mod commands;
pub mod core;
pub mod modules;

use commands::AppState;
use core::logging;
use core::paths::AppPaths;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let paths = AppPaths::detect();
    paths.ensure_created();
    logging::init(paths.log_path.clone());
    logging::info(&format!(
        "DrawBench-rs 启动，工作目录：{}",
        paths.app_dir.display()
    ));

    let state = AppState::new(paths);

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(state)
        .setup(|app| {
            #[cfg(target_os = "windows")]
            {
                use tauri::Manager;
                use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings4;
                use windows_core::Interface;

                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.with_webview(|webview| unsafe {
                        if let Ok(core) = webview.controller().CoreWebView2() {
                            if let Ok(settings) = core.Settings() {
                                let _ = settings.SetAreDefaultContextMenusEnabled(false);
                                if let Ok(settings4) = settings.cast::<ICoreWebView2Settings4>() {
                                    let _ = settings4.SetIsGeneralAutofillEnabled(false);
                                    let _ = settings4.SetIsPasswordAutosaveEnabled(false);
                                }
                            }
                        }
                    });
                }
            }
            let _ = app;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // App
            commands::get_app_paths,
            commands::open_directory,
            commands::open_web_url,
            // Batch
            commands::batch_get_settings,
            commands::batch_save_settings,
            commands::batch_probe_comfy,
            commands::batch_fetch_object_info,
            commands::batch_fetch_loras,
            commands::batch_import_workflow_file,
            commands::batch_import_workflow_json,
            commands::batch_read_image_info,
            commands::batch_start,
            commands::batch_cancel,
            // Gacha
            commands::gacha_get_settings,
            commands::gacha_save_settings,
            commands::gacha_get_combos,
            commands::gacha_roll_prompts,
            // Metadata
            commands::metadata_inspect_file,
            commands::metadata_scan_folder,
            commands::metadata_export_positive_txts,
            // Tagger
            commands::tagger_get_settings,
            commands::tagger_save_settings,
            commands::tagger_scan_models,
            commands::tagger_guess_model_sources,
            commands::tagger_import_models_from,
            commands::tagger_scan_images,
            commands::tagger_get_history,
            commands::tagger_remove_history,
            commands::tagger_clear_history,
            commands::tagger_format_stored_tags,
            commands::tagger_start,
            commands::tagger_pause,
            commands::tagger_resume,
            commands::tagger_cancel,
            commands::tagger_lora_scan_folder,
            commands::tagger_lora_run,
            commands::tagger_lora_commit,
            // Collage
            commands::collage_get_settings,
            commands::collage_save_settings,
            commands::collage_scan_models,
            commands::collage_run,
            commands::collage_cancel,
            // QuickSearch
            commands::quicksearch_get_settings,
            commands::quicksearch_save_settings,
            commands::quicksearch_open,
        ])
        .run(tauri::generate_context!())
        .expect("error while running DrawBench application");
}
