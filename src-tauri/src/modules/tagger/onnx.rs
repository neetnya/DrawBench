use crate::core::logging;
use crate::core::paths::AppPaths;
use ort::execution_providers::{
    CUDAExecutionProvider, CoreMLExecutionProvider, DirectMLExecutionProvider, ExecutionProvider,
};
use ort::session::builder::GraphOptimizationLevel;
use ort::session::{Session, SessionInputValue};
use ort::value::{Tensor, ValueType};
use parking_lot::Mutex;
use std::path::{Path, PathBuf};

static ORT_INITIALIZED: Mutex<bool> = Mutex::new(false);

/// 推理设备偏好（运行时动态检测并按平台自动回退至 CPU）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionDevice {
    Auto,
    Cuda,
    DirectML,
    CoreML,
    Cpu,
}

impl ExecutionDevice {
    pub fn from_str_lossy(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "cuda" | "nvidia" => Self::Cuda,
            "directml" | "dml" => Self::DirectML,
            "coreml" | "apple" => Self::CoreML,
            "cpu" => Self::Cpu,
            _ => Self::Auto,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProviderCandidate {
    Cuda,
    DirectML,
    CoreML,
    Cpu,
}

impl ProviderCandidate {
    fn label(self) -> &'static str {
        match self {
            Self::Cuda => "CUDA",
            Self::DirectML => "DirectML",
            Self::CoreML => "CoreML",
            Self::Cpu => "CPU",
        }
    }
}

/// 动态定位并初始化 onnxruntime 动态库（便携目录优先，避免误加载 Windows System32 的精简版 stub）。
/// 若首次未找到 DLL 不永久缓存错误，用户补放 onnxruntime.dll 后即可直接重试成功。
pub fn ensure_ort_initialized() -> Result<(), String> {
    let mut inited = ORT_INITIALIZED.lock();
    if *inited {
        return Ok(());
    }
    let Some(dll) = find_onnxruntime_lib() else {
        return Err(
            "未找到 onnxruntime.dll，请将 x64 版 onnxruntime.dll 放到程序根目录或 models/ 下（或设置环境变量 ORT_DYLIB_PATH）。"
                .into(),
        );
    };
    ort::init_from(dll.to_string_lossy().as_ref())
        .commit()
        .map_err(|e| format!("初始化 ONNX Runtime 失败（{}）：{e}", dll.display()))?;
    *inited = true;
    Ok(())
}

fn find_onnxruntime_lib() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    const LIB_NAME: &str = "onnxruntime.dll";
    #[cfg(target_os = "macos")]
    const LIB_NAME: &str = "libonnxruntime.dylib";
    #[cfg(all(unix, not(target_os = "macos")))]
    const LIB_NAME: &str = "libonnxruntime.so";

    if let Ok(env_path) = std::env::var("ORT_DYLIB_PATH") {
        let p = PathBuf::from(env_path);
        if p.is_file() {
            return Some(p);
        }
    }

    let paths = AppPaths::detect();
    let mut candidates = vec![
        paths.app_dir.join(LIB_NAME),
        paths.models_dir.join(LIB_NAME),
    ];

    // 仅在测试二进制位于 target/debug/build/... 深层目录时向上查找仓库根目录的 onnxruntime.dll
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.insert(0, dir.join(LIB_NAME));
            if dir.to_string_lossy().contains("target") {
                let mut cur = Some(dir);
                for _ in 0..8 {
                    if let Some(d) = cur {
                        candidates.push(d.join(LIB_NAME));
                        cur = d.parent();
                    }
                }
            }
        }
    }

    candidates.into_iter().find(|p| p.is_file())
}

fn candidate_order(device: ExecutionDevice) -> Vec<ProviderCandidate> {
    match device {
        ExecutionDevice::Auto => {
            #[cfg(target_os = "windows")]
            {
                vec![
                    ProviderCandidate::Cuda,
                    ProviderCandidate::DirectML,
                    ProviderCandidate::Cpu,
                ]
            }
            #[cfg(target_os = "macos")]
            {
                vec![ProviderCandidate::CoreML, ProviderCandidate::Cpu]
            }
            #[cfg(all(unix, not(target_os = "macos")))]
            {
                vec![ProviderCandidate::Cuda, ProviderCandidate::Cpu]
            }
        }
        ExecutionDevice::Cuda => vec![ProviderCandidate::Cuda, ProviderCandidate::Cpu],
        ExecutionDevice::DirectML => vec![ProviderCandidate::DirectML, ProviderCandidate::Cpu],
        ExecutionDevice::CoreML => vec![ProviderCandidate::CoreML, ProviderCandidate::Cpu],
        ExecutionDevice::Cpu => vec![ProviderCandidate::Cpu],
    }
}

fn build_session_for(
    onnx_path: &Path,
    thread_count: usize,
    candidate: ProviderCandidate,
) -> Result<Option<Session>, String> {
    let mut builder = Session::builder()
        .map_err(|e| format!("初始化 ONNX SessionBuilder 失败：{e}"))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| format!("设置图优化级别失败：{e}"))?
        .with_intra_threads(thread_count)
        .map_err(|e| format!("设置推理线程数失败：{e}"))?
        .with_inter_threads(1)
        .map_err(|e| format!("设置 InterOp 线程数失败：{e}"))?;

    match candidate {
        ProviderCandidate::Cuda => {
            let ep = CUDAExecutionProvider::default();
            if !ep.is_available().unwrap_or(false) {
                return Ok(None);
            }
            builder = builder
                .with_execution_providers([ep.build().error_on_failure()])
                .map_err(|e| format!("注册 CUDA EP 失败：{e}"))?;
        }
        ProviderCandidate::DirectML => {
            let ep = DirectMLExecutionProvider::default();
            if !ep.supported_by_platform() || !ep.is_available().unwrap_or(false) {
                return Ok(None);
            }
            // ONNX Runtime DirectML 要求关闭内存复用模式与图内并行执行，避免异常崩溃
            builder = builder
                .with_memory_pattern(false)
                .map_err(|e| format!("DirectML 关闭 memory_pattern 失败：{e}"))?
                .with_parallel_execution(false)
                .map_err(|e| format!("DirectML 关闭 parallel_execution 失败：{e}"))?
                .with_execution_providers([ep.build().error_on_failure()])
                .map_err(|e| format!("注册 DirectML EP 失败：{e}"))?;
        }
        ProviderCandidate::CoreML => {
            let ep = CoreMLExecutionProvider::default();
            if !ep.supported_by_platform() || !ep.is_available().unwrap_or(false) {
                return Ok(None);
            }
            builder = builder
                .with_execution_providers([ep.build().error_on_failure()])
                .map_err(|e| format!("注册 CoreML EP 失败：{e}"))?;
        }
        ProviderCandidate::Cpu => {}
    }

    let session = builder
        .commit_from_file(onnx_path)
        .map_err(|e| format!("加载 ONNX 模型失败（{}）：{e}", onnx_path.display()))?;
    Ok(Some(session))
}

/// WD14 ONNX 模型封装：一次加载、支持 GPU（CUDA / DirectML / CoreML）自动回退与批量推理。
pub struct OnnxTagger {
    session: Session,
    input_name: String,
    pub input_size: usize,
    pub thread_count: usize,
    pub provider: &'static str,
    pub supports_dynamic_batch: bool,
}

impl OnnxTagger {
    pub fn load(onnx_path: &Path, threads: usize, device: ExecutionDevice) -> Result<Self, String> {
        ensure_ort_initialized()?;

        let thread_count = threads.max(1);
        let candidates = candidate_order(device);
        let mut loaded: Option<(Session, &'static str)> = None;
        let mut last_err = None;

        for candidate in candidates {
            match build_session_for(onnx_path, thread_count, candidate) {
                Ok(Some(session)) => {
                    logging::info(&format!(
                        "WD14 ONNX 模型已加载（{}，后端：{}）",
                        onnx_path.display(),
                        candidate.label()
                    ));
                    loaded = Some((session, candidate.label()));
                    break;
                }
                Ok(None) => {
                    if device != ExecutionDevice::Auto && candidate != ProviderCandidate::Cpu {
                        logging::warn(&format!(
                            "当前 onnxruntime 动态库不包含 {} 支持，将回退到 CPU。",
                            candidate.label()
                        ));
                    }
                }
                Err(err) => {
                    if candidate != ProviderCandidate::Cpu {
                        logging::warn(&format!(
                            "初始化 {} 推理后端失败，将尝试回退：{err}",
                            candidate.label()
                        ));
                    }
                    last_err = Some(err);
                }
            }
        }

        let (session, provider) = match loaded {
            Some(pair) => pair,
            None => {
                return Err(last_err.unwrap_or_else(|| {
                    format!("加载 ONNX 模型失败（{}）", onnx_path.display())
                }));
            }
        };

        let (input_name, input_size, supports_dynamic_batch) = match session.inputs.first() {
            Some(inp) => {
                let (size, dynamic_batch) = match &inp.input_type {
                    ValueType::Tensor { shape, .. } if shape.len() == 4 => {
                        if shape[1] == 3 && shape[3] != 3 {
                            return Err(format!(
                                "不支持 NCHW 布局的 ONNX 模型（输入形状 {:?}），请使用标准 WD14 NHWC 模型。",
                                shape
                            ));
                        }
                        if shape[3] > 0 && shape[3] != 3 {
                            return Err(format!(
                                "ONNX 模型输入通道数不支持（输入形状 {:?}，需要 3 通道 NHWC）。",
                                shape
                            ));
                        }
                        if shape[1] > 0 && shape[2] > 0 && shape[1] != shape[2] {
                            return Err(format!(
                                "ONNX 模型输入宽高不一致（输入形状 {:?}），暂仅支持正方形 WD14 模型。",
                                shape
                            ));
                        }
                        let size = if shape[1] >= 32 {
                            let s = shape[1] as usize;
                            if s > 2048 {
                                return Err(format!(
                                    "ONNX 模型输入尺寸超出允许上限（{s} > 2048）。"
                                ));
                            }
                            s
                        } else {
                            448
                        };
                        let dynamic_batch = shape[0] <= 0;
                        (size, dynamic_batch)
                    }
                    _ => (448, false),
                };
                (inp.name.clone(), size, dynamic_batch)
            }
            None => return Err("ONNX 模型没有输入节点".into()),
        };

        Ok(Self {
            session,
            input_name,
            input_size,
            thread_count,
            provider,
            supports_dynamic_batch,
        })
    }

    pub fn is_gpu(&self) -> bool {
        self.provider != "CPU"
    }

    /// 推荐批量推理大小：CUDA 支持动态 batch 时最多合并 4 张；DirectML 保持单张以避免动态 shape 重编译。
    pub fn preferred_batch_size(&self) -> usize {
        if self.provider == "CUDA" && self.supports_dynamic_batch {
            4
        } else {
            1
        }
    }

    /// 把单张预处理好的 BGR NHWC float32 数据送进模型，返回全部标签概率。
    pub fn run(&mut self, data: Vec<f32>) -> Result<Vec<f32>, String> {
        let mut batch = self.run_batch(data, 1)?;
        batch
            .pop()
            .ok_or_else(|| "ONNX 推理返回空结果".to_string())
    }

    /// 把连续拼接的 B 张 BGR NHWC float32 数据一次性送进模型，返回每张图的标签概率。
    pub fn run_batch(&mut self, data: Vec<f32>, batch_size: usize) -> Result<Vec<Vec<f32>>, String> {
        if batch_size == 0 {
            return Ok(Vec::new());
        }
        let per_image = self
            .input_size
            .checked_mul(self.input_size)
            .and_then(|v| v.checked_mul(3))
            .ok_or_else(|| "模型输入尺寸溢出".to_string())?;
        let expected = per_image
            .checked_mul(batch_size)
            .ok_or_else(|| "批次输入尺寸溢出".to_string())?;
        if data.len() != expected {
            return Err(format!(
                "输入数据长度 {} 与模型输入 {} 不一致",
                data.len(),
                expected
            ));
        }

        let shape = [batch_size, self.input_size, self.input_size, 3];
        let tensor = Tensor::from_array((shape, data))
            .map_err(|e| format!("构造输入 Tensor 失败：{e}"))?;

        let inputs: Vec<(&str, SessionInputValue<'_>)> =
            vec![(self.input_name.as_str(), SessionInputValue::from(tensor))];

        let outputs = self
            .session
            .run(inputs)
            .map_err(|e| format!("ONNX 推理执行失败：{e}"))?;

        if outputs.len() == 0 {
            return Err("ONNX 模型未返回任何输出张量".into());
        }
        let (_out_shape, slice) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("提取输出 Tensor 失败：{e}"))?;

        if slice.is_empty() {
            return Err("ONNX 模型返回空输出张量".into());
        }
        if !slice.len().is_multiple_of(batch_size) {
            return Err(format!(
                "模型输出长度 {} 无法按 batch={} 均分",
                slice.len(),
                batch_size
            ));
        }

        let stride = slice.len() / batch_size;
        if stride == 0 {
            return Err("ONNX 模型单张输出长度为 0".into());
        }
        let mut results = Vec::with_capacity(batch_size);
        for chunk in slice.chunks_exact(stride) {
            results.push(chunk.to_vec());
        }
        Ok(results)
    }

    /// 预热一次空推理，触发算子初始化，避免首张图计时失真。
    pub fn warmup(&mut self) -> Result<(), String> {
        let zeros = vec![0.0_f32; self.input_size * self.input_size * 3];
        let _ = self.run(zeros)?;
        Ok(())
    }
}
