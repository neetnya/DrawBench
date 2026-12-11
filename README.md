# DrawBench

围绕 ComfyUI 出图流程的本地桌面工作台，集成六个常用工具：

| 模块 | 功能 | 依赖 |
| --- | --- | --- |
| 批量提交 | 管理 ComfyUI 工作流与全局 LoRA 库，按提示词 / LoRA / 参考图队列批量排队 | ComfyUI 运行中 |
| 提示词抽卡 | 按模块化 Danbooru 词库自由勾选维度生成提示词，支持预设管理 | — |
| 参数读取 | 读取 PNG / WebP / JPEG 内嵌的 ComfyUI / WebUI / NovelAI 生成参数 | — |
| 反推标签 | 本地 WD14 ONNX 模型批量反推标签，结果自动归档至 CSV | 自备模型与 `onnxruntime.dll` |
| 对比图 | 按模型文件夹或多图平铺生成带标注的对比拼图 | — |
| 快捷搜索 | 按自定义网址模板一键打开默认浏览器搜索 | — |

模块间可直接联动：抽卡、参数读取、反推标签的结果均可一键「发送到」或「追加到」批量提交队列。

## 便携目录结构

程序与数据同目录存放，整包拷贝即可迁移；删除 `data\` 即恢复默认配置：

```text
DrawBench.exe
onnxruntime.dll   # WD14 反推所需（ONNX Runtime Windows x64）
engine\           # 抽卡词库（tagGroup_*.json）
models\           # 自备 WD14 模型（xxx.onnx + 同名 xxx.csv）
data\             # 运行时自动生成
  settings.json   # 全部模块配置
  results.csv     # 反推标签历史记录
  app.log         # 运行日志
```

## 编译

需要 Rust 工具链（`cargo`）：

```powershell
cd src-tauri
cargo build --release
```

编译产物位于 `src-tauri\target\release\DrawBench.exe`。将 `engine\` 目录（以及使用反推所需的 `onnxruntime.dll` 与 `models\`）放到与 `DrawBench.exe` 同级目录即可运行。编译完成后可执行 `cargo clean` 清理 `target\` 缓存。

## 命令行模式（WD14 反推）

```powershell
.\DrawBench.exe tagger --cli D:\图片 --threshold 0.35 --char-threshold 0.85
.\DrawBench.exe --cli D:\图片
```
