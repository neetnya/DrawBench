use super::catalog::scan_models;
use super::models::TaggerOptions;
use super::onnx::{ExecutionDevice, OnnxTagger};
use super::preprocess::prepare_wd14_input;
use super::results::ResultWriter;
use super::runner::{run_batch_blocking, PauseFlag};
use super::vocabulary::TagVocabulary;
use crate::core::paths::AppPaths;
use crate::core::scanner::{matches_ext, scan_images, ScanOptions, TAGGABLE_EXTS};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;

pub fn wants_cli(args: &[String]) -> bool {
    args.iter().any(|a| a.eq_ignore_ascii_case("--cli"))
}

/// 兼容原版命令行调用：
/// `DrawBench.exe tagger --cli <目录或图片...> [参数]`
/// `DrawBench.exe --cli <目录或图片...> [参数]`
pub fn run_cli(args: &[String], app_paths: &AppPaths) -> i32 {
    let mut input_paths: Vec<String> = Vec::new();
    let mut model_path: Option<PathBuf> = None;
    let mut threshold = 0.35_f64;
    let mut char_threshold = 0.85_f64;
    let mut device = ExecutionDevice::Auto;
    let mut threads = std::thread::available_parallelism()
        .map(|n| (n.get() / 2).clamp(1, 8))
        .unwrap_or(4);
    let mut csv_out: Option<PathBuf> = None;
    let mut dump_path: Option<PathBuf> = None;
    let mut underscore = true;
    let mut trailing = false;
    let mut escape_parens = false;
    let mut quiet = false;

    let mut i = 0usize;
    while i < args.len() {
        let a = args[i].as_str();
        let next_val = |idx: &mut usize| -> Result<String, String> {
            *idx += 1;
            args.get(*idx)
                .cloned()
                .ok_or_else(|| format!("参数 {a} 缺少值"))
        };

        let res: Result<(), String> = (|| {
            match a {
                "tagger" | "--cli" => {}
                "--model" => model_path = Some(PathBuf::from(next_val(&mut i)?)),
                "--threshold" => {
                    threshold = next_val(&mut i)?
                        .parse()
                        .map_err(|_| "无效的 --threshold 数值".to_string())?;
                }
                "--char-threshold" => {
                    char_threshold = next_val(&mut i)?
                        .parse()
                        .map_err(|_| "无效的 --char-threshold 数值".to_string())?;
                }
                "--device" => {
                    device = ExecutionDevice::from_str_lossy(&next_val(&mut i)?);
                }
                "--threads" => {
                    threads = next_val(&mut i)?
                        .parse()
                        .map_err(|_| "无效的 --threads 数值".to_string())?;
                }
                "--csv" => csv_out = Some(PathBuf::from(next_val(&mut i)?)),
                "--dump" => dump_path = Some(PathBuf::from(next_val(&mut i)?)),
                "--underscore" => underscore = true,
                "--no-underscore" => underscore = false,
                "--trailing" => trailing = true,
                "--no-trailing" => trailing = false,
                "--escape-parens" => escape_parens = true,
                "--no-escape-parens" => escape_parens = false,
                "--quiet" => quiet = true,
                other => input_paths.push(other.to_string()),
            }
            Ok(())
        })();

        if let Err(msg) = res {
            eprintln!("参数错误：{msg}");
            return 2;
        }
        i += 1;
    }

    if input_paths.is_empty() {
        eprintln!(
            "用法: DrawBench.exe tagger --cli <目录或图片...> [--model <onnx>] [--device auto|cuda|directml|coreml|cpu] \
             [--threshold 0.35] [--char-threshold 0.85] [--threads 8] [--csv out.csv] [--no-underscore] \
             [--trailing] [--escape-parens] [--quiet]"
        );
        return 2;
    }

    app_paths.ensure_created();

    let model = match model_path {
        Some(p) => p,
        None => {
            let models = scan_models(&app_paths.models_dir);
            let Some(first) = models.first() else {
                eprintln!(
                    "未在 {} 找到 onnx+csv 模型",
                    app_paths.models_dir.display()
                );
                return 3;
            };
            PathBuf::from(&first.onnx_path)
        }
    };

    let csv_vocab_path = model.with_extension("csv");
    if !csv_vocab_path.is_file() {
        eprintln!("缺少标签 csv: {}", csv_vocab_path.display());
        return 3;
    }

    let files = collect_images(&input_paths);
    if files.is_empty() {
        eprintln!("没有找到图片文件");
        return 4;
    }

    if let Some(dump) = dump_path {
        if let Err(e) = dump_scores(&model, &csv_vocab_path, &files, threads, device, &dump) {
            eprintln!("导出分数失败：{e}");
            return 1;
        }
        return 0;
    }

    let options = TaggerOptions {
        threshold,
        character_threshold: char_threshold,
        replace_underscore: underscore,
        trailing_comma: trailing,
        escape_parens,
    };

    println!(
        "模型: {}  线程: {}  图片: {}  阈值: {}/{}",
        model.file_name().and_then(|s| s.to_str()).unwrap_or(""),
        threads,
        files.len(),
        threshold,
        char_threshold
    );

    let writer = ResultWriter::new(csv_out.unwrap_or_else(|| app_paths.tagger_csv_path.clone()));
    let pause = Arc::new(PauseFlag::new());
    let cancel = Arc::new(AtomicBool::new(false));

    match run_batch_blocking(
        &files,
        &model,
        &csv_vocab_path,
        threads,
        device,
        &options,
        Some(&writer),
        pause,
        cancel,
        |u| {
            if u.state == "done" && !quiet {
                println!("{}\t{}\t{}", u.path, u.tag_count, u.tags);
            } else if u.state == "failed" {
                println!(
                    "{}\tERROR\t{}",
                    u.path,
                    u.error.unwrap_or_else(|| "未知错误".into())
                );
            }
        },
    ) {
        Ok(out) => {
            let avg_infer = out.total_infer_ms / out.ok.max(1) as u64;
            let avg_all = out.total_ms / (out.ok + out.failed).max(1) as u64;
            println!(
                "完成 [{}]: 成功 {}，失败 {}，总用时 {:.1}s（推理 {} ms/张，含解码约 {} ms/张）",
                out.provider,
                out.ok,
                out.failed,
                out.total_ms as f64 / 1000.0,
                avg_infer,
                avg_all
            );
            if out.failed == 0 {
                0
            } else {
                1
            }
        }
        Err(e) => {
            eprintln!("失败: {e}");
            1
        }
    }
}

fn collect_images(inputs: &[String]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in inputs {
        let p = Path::new(raw);
        if p.is_file() {
            if matches_ext(p, TAGGABLE_EXTS) {
                let key = p.to_string_lossy().to_ascii_lowercase();
                if seen.insert(key) {
                    out.push(p.to_path_buf());
                }
            }
        } else if p.is_dir() {
            for f in scan_images(
                p,
                &ScanOptions {
                    recursive: true,
                    extensions: TAGGABLE_EXTS,
                    skip_underscore_dirs: false,
                },
            ) {
                let key = f.to_string_lossy().to_ascii_lowercase();
                if seen.insert(key) {
                    out.push(f);
                }
            }
        }
    }
    out
}

fn dump_scores(
    model: &Path,
    csv_path: &Path,
    files: &[PathBuf],
    threads: usize,
    device: ExecutionDevice,
    dump_path: &Path,
) -> Result<(), String> {
    let vocab = TagVocabulary::load(csv_path)?;
    let mut tagger = OnnxTagger::load(model, threads, device)?;
    tagger.warmup()?;

    let mut root = Map::new();
    for file in files {
        let sw = Instant::now();
        let (input_data, w, h) = prepare_wd14_input(file, tagger.input_size)?;
        let probs = tagger.run(input_data)?;
        let mut scores = Map::new();
        for (i, &p) in probs.iter().enumerate().take(vocab.entries.len()) {
            if p > 0.01 {
                scores.insert(
                    vocab.entries[i].name.clone(),
                    Value::from(p as f64),
                );
            }
        }
        let base_name = file
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let key = if root.contains_key(&base_name) {
            file.to_string_lossy().to_string()
        } else {
            base_name
        };
        eprintln!("{key}  {w}x{h}  {}ms", sw.elapsed().as_millis());
        root.insert(key, Value::Object(scores));
    }

    let text = serde_json::to_string_pretty(&Value::Object(root))
        .map_err(|e| format!("序列化分数 JSON 失败：{e}"))?;
    fs::write(dump_path, text).map_err(|e| format!("写入分数文件失败：{e}"))?;
    println!("分数已导出: {}", dump_path.display());
    Ok(())
}
