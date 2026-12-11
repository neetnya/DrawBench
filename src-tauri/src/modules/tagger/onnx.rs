use crate::core::paths::AppPaths;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::{Session, SessionInputValue};
use ort::value::{Tensor, ValueType};
use parking_lot::Mutex;
use std::path::{Path, PathBuf};

static ORT_INITIALIZED: Mutex<bool> = Mutex::new(false);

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

/// WD14 ONNX 模型封装：一次加载、串行重复推理。
pub struct OnnxTagger {
    session: Session,
    input_name: String,
    pub input_size: usize,
    pub thread_count: usize,
}

impl OnnxTagger {
    pub fn load(onnx_path: &Path, threads: usize) -> Result<Self, String> {
        ensure_ort_initialized()?;

        let thread_count = threads.max(1);
        let session = Session::builder()
            .map_err(|e| format!("初始化 ONNX SessionBuilder 失败：{e}"))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| format!("设置图优化级别失败：{e}"))?
            .with_intra_threads(thread_count)
            .map_err(|e| format!("设置推理线程数失败：{e}"))?
            .with_inter_threads(1)
            .map_err(|e| format!("设置 InterOp 线程数失败：{e}"))?
            .commit_from_file(onnx_path)
            .map_err(|e| format!("加载 ONNX 模型失败（{}）：{e}", onnx_path.display()))?;

        let (input_name, input_size) = match session.inputs.first() {
            Some(inp) => {
                let size = match &inp.input_type {
                    ValueType::Tensor { shape, .. } => {
                        if shape.len() == 4 {
                            if shape[1] == 3 && shape[3] != 3 {
                                return Err(format!(
                                    "不支持 NCHW 布局的 ONNX 模型（输入形状 {:?}），请使用标准 WD14 NHWC 模型。",
                                    shape
                                ));
                            }
                            if shape[1] >= 32 {
                                shape[1] as usize
                            } else {
                                448
                            }
                        } else {
                            448
                        }
                    }
                    _ => 448,
                };
                (inp.name.clone(), size)
            }
            None => return Err("ONNX 模型没有输入节点".into()),
        };

        Ok(Self {
            session,
            input_name,
            input_size,
            thread_count,
        })
    }

    /// 把预处理好的 BGR NHWC float32 数据送进模型，返回全部标签概率。
    pub fn run(&mut self, data: Vec<f32>) -> Result<Vec<f32>, String> {
        let expected = self.input_size * self.input_size * 3;
        if data.len() != expected {
            return Err(format!(
                "输入数据长度 {} 与模型输入 {} 不一致",
                data.len(),
                expected
            ));
        }

        let shape = [1usize, self.input_size, self.input_size, 3];
        let tensor = Tensor::from_array((shape, data))
            .map_err(|e| format!("构造输入 Tensor 失败：{e}"))?;

        let inputs: Vec<(&str, SessionInputValue<'_>)> =
            vec![(self.input_name.as_str(), SessionInputValue::from(tensor))];

        let outputs = self
            .session
            .run(inputs)
            .map_err(|e| format!("ONNX 推理执行失败：{e}"))?;

        let (_out_shape, slice) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("提取输出 Tensor 失败：{e}"))?;

        Ok(slice.to_vec())
    }

    /// 预热一次空推理，触发算子初始化，避免首张图计时失真。
    pub fn warmup(&mut self) -> Result<(), String> {
        let zeros = vec![0.0_f32; self.input_size * self.input_size * 3];
        let _ = self.run(zeros)?;
        Ok(())
    }
}
