# Votype v2

轻量、低延迟、本地优先的新一代语音听写与智能润色工作台（macOS 完整原生落地，Windows / Linux 保留跨平台抽象层）。

- **极低后台占用**：关闭主窗口立即销毁 WebView，仅保留 Rust 微内核、菜单栏托盘与原生悬浮胶囊常驻（物理内存占用 `< 100 MiB`）。
- **端侧极速推理与侧车隔离**：主进程不静态链接任何冲突 C++ 推理库；本地语音识别（`votype-asr`）与本地大模型润色（`votype-llm`，Metal 加速 + 前缀 KV 预热 + 双参考 4-gram 推测解码）完全隔离在独立侧车进程，空闲自动释放内存。
- **原生毛玻璃悬浮体验**：macOS 纯 `objc2`（CoreGraphics / CoreText）独立渲染线程驱动多款声波胶囊、实时流式出字、晃鼠悬浮球、`I-Beam` 光标连击开录与看屏问答浮窗。
- **单一模型池与安全上屏**：本地离线模型、Apple Speech / Apple Intelligence 与在线模型平级统一管理；支持任意软件选区原地语音改写、独立二次改写弹窗、一键回插上一个应用、隐私脱敏、分应用规则与持续纠错学习。
- **平滑兼容 Votype v1 数据**：v2 使用独立数据库 `votype.db` 与 `settings.json`，与 v1 的 `history.db` / `settings_store.json` 同目录共存互不覆盖，并支持只读幂等导入旧库历史与零拷贝共享旧模型和录音。

---

## 仓库结构

```text
.
├── Cargo.toml                 # Rust Workspace（v2.0.0）
├── crates/
│   ├── votype-core/           # 跨平台业务微内核（音频/VAD/流式协议/模型池/脱敏/WAL SQLite/安全粘贴/本地 API）
│   ├── overlay-core/          # 悬浮胶囊状态机、动画与排版核心
│   ├── overlay-macos/         # macOS 纯 objc2 原生悬浮层与独立渲染线程
│   ├── asr-worker/            # 隔离 ASR 侧车二进制（votype-asr）
│   └── llm-worker/            # 隔离 LLM 侧车二进制（votype-llm）
├── macos-helpers/             # Swift 原生辅助工具（Apple Speech 流式、Vision 本地 OCR、通讯录只读导入）
├── apps/desktop/              # Tauri 2 + React + TypeScript + Tailwind CSS 4 浅色工作台
├── scripts/                   # 开发启动（dev.sh）与签名打包脚本（package-macos-app.sh）
├── LICENSE                    # MIT 开源协议
└── THIRD_PARTY_NOTICES.md     # 第三方开源组件声明与生态致谢
```

---

## 本地开发与打包（macOS）

### 前置依赖
- macOS 14.0+（Apple Silicon 推荐）
- Rust 工具链（`cargo` / `rustc`）
- Node.js / [Bun](https://bun.sh)
- Xcode Command Line Tools（用于编译 Swift 辅助工具）

### 开发模式运行
```bash
bash scripts/dev.sh
```

### 测试与校验
```bash
# 前端类型检查、单测与生产构建
cd apps/desktop && bun install && npx tsc --noEmit && npm run test && npm run build

# Rust 格式化、静态检查与全工作区单测
cargo fmt --all -- --check
cargo clippy --workspace -- -D warnings
cargo test --workspace
```

### 打包与签名 macOS `.app`
```bash
bash scripts/package-macos-app.sh
```
生成的可签名安装包位于 `target/release/bundle/macos/Votype.app`。若本机存在开发者签名证书，脚本会自动使用稳定证书签名以保留 macOS 麦克风与辅助功能授权；也可通过 `VOTYPE_CODESIGN_IDENTITY` 显式指定证书名。

---

## 致谢与声明

- **Votype v1 与 `transcribe-rs` / Handy（MIT）**：感谢 CJ Pais 与开源语音输入社区在离线语音识别方向上的早期探索；Votype v1 历史归档保留在仓库 `v1` 分支与 `v1-final` 标签中。
- **SayIt / 说吧！（GPL-3.0）**：致谢其在原生轻量悬浮交互、本地前缀 KV 预热与推测解码工作流上的设计启发。**Votype v2 全部代码均为独立从零重写，未复制或包含其任何源码**；若用户在应用内按需下载第三方公开模型（如 `SayIt-Polish`、SenseVoice、Qwen3-ASR 等），对应模型权重遵循各自上游模型许可，不随本仓库分发。
- **底层开源项目**：感谢 `llama.cpp`、`llama-cpp-rs`、`transcribe-cpp`、`Tauri`、`React`、`Tailwind CSS`、`Lucide` 与 `SQLite` 等优秀开源项目。完整许可声明请见 [THIRD_PARTY_NOTICES.md](./THIRD_PARTY_NOTICES.md)。

---

## 开源协议

本项目基于 [MIT License](./LICENSE) 开源。
