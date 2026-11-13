---
name: "上游 Handy v0.9.x 能力迁移（总纲）"
tags: [migration, upstream, engine, audio, paste, shortcut]
depends_on: [feat/transcribe-cpp-engine]
estimate: "分 6 期，详见各期"
---

## 意图

"将上游 cjpais/Handy 在 v0.8.2（我们镜像同步点 2026-03-29）至 v0.9.7（2026-09-18）之间沉淀的能力全量迁移进 Votype：低风险独立模块全部先搬（后处理健壮性、音频管线修复、可靠粘贴、VAD、快捷键交互），核心重大能力全量搬（transcribe-cpp 0.2.x 引擎级流式转录、activation 状态机），UI 仅做必要的最小改动（上游已转 React，可对照移植但不追求视觉对齐）。"

## 约束

- 遵守 CLAUDE.md runtime rules：非 async 上下文禁用 `tokio::spawn`；coordinator 线程禁 `block_on`；快捷键注册同步。
- 每期独立可验证：`cargo test`/`cargo check` 通过 + 对应验收场景，合入 dev 后再开下期。
- 上游提交仅为参考实现，移植时必须适配 Votype 的模块布局（`actions/`、`managers/`、`audio_toolkit/`）与设置体系，禁止整仓 checkout 上游文件覆盖。
- Votype 独有能力（openai_api_server、多模型对比、review window、smart routing）为不可回归项。
- transcribe-cpp 从 0.1.3 升级到 0.2.3 属于破坏性 API 变更窗口，放最后一期。

## 已定决策

- **分 6 期，按风险从低到高**：小修复 → 音频管线 → 粘贴 → VAD/交互 → 流式引擎。理由：先落地能独立验证的修复，把需要动 recorder/coordinator 骨架的改动推后。
- **UI 从简**：上游功能仅需最小前端接线（设置开关、事件监听），不做上游样式移植。理由：用户明确要求。
- **平台优先级 macOS 先行**：Votype 本地 ASR 实际仅 macOS 维护；Windows/Linux 专属修复（wtype/Enigo/registry）仅在有通用回退时顺带移植。
- **不搬项**：accessory 启动（已有）、OpenCC（已有）、filler 基础版（已有，仅做 #1738 语言门控增强）、空转录跳过（已有）、updater/sha256（已有）、API server 与文件转录（上游无）。

## 边界

### 允许修改

- 各期明细见下方"分期清单"内涉及文件；总体为 `src-tauri/src/**`、`src-tauri/Cargo.toml`、必要的 `src/` 接线与 `src-tauri/resources/prompts/`。

### 禁止

- 禁止改动 `src-tauri/src/openai_api_server.rs` 的对外协议（多客户端依赖）。
- 禁止在迁移中顺带重构无关模块（防范围蔓延）。

## 排除范围

- 上游 i18n/翻译批量提交、docs、CI/nix/AppImage 打包类提交。
- 上游 debug UI / live log viewer 的完整体验（仅 Rust 侧环形缓冲可选顺带）。
- 多声道输入通道选择（#1254）：与 Votype recorder 下混模型冲突，暂不做，留观察。

## 分期清单

### Phase 1 — 后处理与文本小修复（低风险，独立）✅ 已完成（e4640df3）

| 项               | 上游参考         | 说明                                                                                                           | 状态 |
| ---------------- | ---------------- | -------------------------------------------------------------------------------------------------------------- | ---- |
| 重试去 reasoning | `148e5492` #1809 | LLM 400/422 时一次性去掉 reasoning 字段重试；接入 `core.rs` 与 `extensions.rs` 两条执行路径                    | ✅   |
| 压缩响应修复     | `1bcbfc4c` #1548 | LLM HTTP 客户端支持 gzip/brotli 响应解压                                                                       | ✅   |
| stream:false     | `2211da65`       | 后处理请求显式关闭流式，避免部分端点默认流式返回异常                                                           | ✅   |
| filler 语言门控  | `4cd49950` #1738 | 双层词表（通用层 + 语言门控层，whatlang/isolang 证据链 ≥0.9 fail-closed），替换 `audio_toolkit/text.rs` 现实现 | ✅   |

### Phase 2 — 音频采集管线（动 recorder，整体对齐）✅ 已完成

| 项                       | 上游参考         | 说明                                                    | 状态                                               |
| ------------------------ | ---------------- | ------------------------------------------------------- | -------------------------------------------------- |
| 无音频录音后卸载模型     | `dc5bdc9d` #2106 |                                                         | ✅                                                 |
| 模型文件被删恢复         | `e4ae0d44` #1918 | 优雅提示 + 可重下                                       | ✅                                                 |
| cpal 阻塞出主线程        | `b4453a29` #1716 | lock-free is_recording                                  | ✅                                                 |
| 尾部音频保护             | `df216832` #1958 | stop 时冲刷重采样器残留 + VadTailReport + 加长 hangover | ✅                                                 |
| mic callback 实时安全    | `d54c88eb` #1954 | rtrb 无锁环 + capture worker（整文件级对齐）            | ✅                                                 |
| 空闲跳过 level/resampler | `db003f38` #1873 | always-on 模式下非录音帧不做 FFT/重采样                 | ✅ 由 #1954 移植吸收（ChunkDisposition::Discard）  |
| capture worker 死亡恢复  | `a4348beb` #1838 | 自动重建流                                              | ✅ needs_reopen + manager 检测重建                 |
| 断连回退默认麦克风       | `c89b7bf3` #1874 |                                                         | ✅ DesiredMicrophone/回退持久化 + settings-changed |
| mic level 校准           | `76b44d83` #1813 | 修平 meter 不动的问题                                   | ➖ 降级为实测调参（见偏差表）                      |

### Phase 3 — 可靠粘贴 `paste_tx/` ✅ 已完成

- 上游参考：`a70ac84f` #1812、`b1b2d9f9` #1847、`3ed2b219` #1231（保留非文本剪贴板内容）、`bc7facea`（paste delay 上限）。
- 移植 `TxState`/`evaluate` 平台无关核心 + macOS `NSPasteboard` 懒承诺路径；Windows 延迟渲染路径本期只做骨架。✅
- 与 Votype 现有 `clipboard.rs` paste-and-restore 合并，`settings.reliable_paste` 默认关、失败回退 legacy。✅
- `3ed2b219` 一并移植：legacy 路径剪贴板快照支持图片（无文本时才探测，修复截图被清）；`b1b2d9f9` 纯 Windows、`bc7facea` 前端 PasteDelay Votype 无对应组件，均跳过。

### Phase 4 — VAD 与快捷键交互 ✅ 已完成（6abffd39 / e4ca678a / cf1adc97）

| 项                         | 上游参考                            | 说明                                                                     | 状态                                                                                                                                         |
| -------------------------- | ----------------------------------- | ------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------- |
| compound shortcut 名称修复 | `141f981d` #1862                    | 紧凑存储名 + 展示标签分离；双后端解析测试                                | ✅（keyboard.ts 适配 Votype parseKeyCombination 结构；随带 handy-keys 0.3.2→0.3.4 以获得 printscreen 解析）                                  |
| reset binding ID 校验      | `a6eed754` #2033                    | `get_stored_binding(&AppSettings, id) -> Result` + 2 测试                | ✅                                                                                                                                           |
| earshot VAD                | `20ada47d` #1967                    | `VoiceActivityDetector` trait 抽象（Phase 2 已铺好），`vad_backend` 设置 | ✅（command 放 commands/audio.rs 无 specta，前端 plain invoke；Selector 挂专家模式组）                                                       |
| activation 状态机          | `c62a5fcd` #1971 + `c6fa60da` #1910 | Auto PTT + toggle 奇偶性，对齐 coordinator start/stop                    | ✅（纯 CoordinatorState 整机上提，命名映射 Hold=PTT；hold_threshold_ms 设置+滑块仅自动模式显示；overlay generation Votype 已有等效机制跳过） |

### Phase 5 — 引擎级流式转录（重大）✅ 已完成

- transcribe-cpp 0.1.3 → 0.2.3（crates.io，macOS metal），适配 `Session::stream()` API 变更。
- 移植 StreamRouter：recorder 逐帧喂 16k PCM、tentative/committed 事件、finalize_stream、失败回退 batch；VAD 退化为仅控起停（Streaming policy, hangover ~1650ms）。
- 前端仅接 overlay/review 的 `stream-text-event` 展示，替换现有 realtime_worker_loop 伪流式（保留为流式模型不可用时的回退）。
- 模型能力位 `supports_streaming` 并入现有 catalog（Phase 2 GGUF 外部化目录）。

| 项              | 上游参考                       | 说明                                                                           | 状态                                                                                                                                                                    |
| --------------- | ------------------------------ | ------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 5a 引擎升级     | transcribe-cpp 0.2.3           | `Session::stream`/`StreamOptions`/`StreamUpdate` API                           | ✅（`cb4ae3a6`；Votype batch 用法零破坏，422 测试全绿）                                                                                                                 |
| 5b StreamRouter | 上游 transcription.rs 流式机器 | Router 四标志协议、worker 租约、StreamPerf、drain 回退、finalize 握手 30s 超时 | ✅（`4e64222a`；单文件放置；后处理链提取为 `post_process_transcript` 供 batch/stream 共用；事件 plain emit 无 specta；cancel 路径含 FinishGuard 兜底 + utils 全局取消） |
| 能力位透出      | catalog→ModelInfo              | `supports_streaming` catalog→ModelInfo→start 门控                              | ✅（用户自定义模型默认 false；不做上游"发现即 probe 持久化"）                                                                                                           |
| 5c overlay 接线 | 上游 RecordingOverlay 流式卡   | stream-text-event committed/tentative 渲染                                     | ✅（`d996d0fb`；最小接线进 Votype 现有 realtime 槽位）                                                                                                                  |

**Phase 5 偏差表**

| #   | 上游做法                                                            | Votype 做法                                                                                                                         | 原因                                                       |
| --- | ------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------- |
| 1   | 流式卡整体重设计（scard/caret/pinned-scroll/working pill）          | 复用现有 realtime 槽位，tentative 降透明度渲染                                                                                      | UI 最小接线原则；上游是 React 重写版覆盖层，结构差异大     |
| 2   | `resolve_output_language_evidence` + `effective_language_for_model` | 沿用 Votype `normalize_language` 证据链，snapshot().language 作 ModelDetected                                                       | 上游依赖 Votype 没有的 ModelInfo.supported_languages 体系  |
| 3   | stream-phase-event 驱动覆盖层 spinner                               | Rust 侧保留 emit；前端已监听 `working` 相位提前切换 transcribing（recording 态内一行 setState），`Polishing` 变体留待后处理相位接线 | 避免与 show-overlay 状态机竞争：仅做提前量，不建第二状态机 |
| 4   | 流式仅主路径                                                        | 流式仅在本地主 ASR（非 online_asr_enabled）时启用；在线模式伪流式预览不变                                                           | Votype 特有在线 ASR 分流                                   |

**待真机验证**：流式模型实测（catalog 中 streaming=true 的 GGUF，如 voxtral-realtime/moonshine-streaming 系）overlay 实时文本显示、finalize 回退 batch 路径、取消后引擎租约释放。

### Phase 6 — Secure Input（macOS）✅ 已完成

| 项              | 上游参考         | 说明                                                                                                                         | 状态                                                                                 |
| --------------- | ---------------- | ---------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------ |
| 监控与状态事件  | `d001fcd9` #1785 | 轮询 `IsSecureEventInputEnabled`、sustained 判定、culprit 定位、`secure-input-changed` 事件、tray 警告图标/菜单项/tooltip    | ✅                                                                                   |
| Carbon 影子回退 | `00d25549` #2002 | `reconcile_fallback` 序列化注册防丢 release；degraded/uncovered 分类；Cancel 绑定录音期间动态影子注册；录制器拒绝+toast 提示 | ✅（跳过上游 post-process 条件绑定，Votype 无该绑定）                                |
| 前端横幅        | 同上             | `SecureInputWarning.tsx`（tabler 图标 + plain invoke，未依赖 bindings.ts）；en/zh i18n；`--color-warning` 主题变量           | ✅（KeyboardDiagnostic 调试 UI 按 spec 排除，仅保留 `run_keyboard_diagnostic` 命令） |

## 验收场景

### 1. Phase 1 happy — reasoning 重试

- **Given**: 配置的 LLM 端点对 reasoning_effort 参数返回 400
- **When**: 触发后处理
- **Then**: 自动去参重试成功，llm_call_log 记录一次 fallback

### 2. Phase 2 happy — 尾音不丢

- **Given**: always-on 录音模式，句尾有 300ms 浊音
- **When**: 松开热键停止
- **Then**: 转录文本包含尾句完整词；日志无 VadTailReport 扣帧告警

### 3. Phase 3 edge — receipt 超时

- **Given**: reliable_paste 开启，目标输入框拒收粘贴
- **When**: 8s 内无 receipt
- **Then**: 剪贴板原样恢复，overlay 提示失败，不重复注入按键

### 4. Phase 5 happy — 流式部分结果

- **Given**: 选择支持 streaming 的 GGUF Whisper 模型
- **When**: 按住说话 3 秒
- **Then**: overlay 在停止前已显示 tentative 文本；停止后 committed 文本与 batch 回退路径一致可用

### 5. 回归 — Votype 独有能力

- **Given**: 任一 Phase 合入后
- **When**: 跑现有测试套件 + 手动触发 smart routing / 多模型对比 / API server
- **Then**: 行为与合入前一致

## Implementation Deviations

| Phase | 计划                                                                                     | 实际                                                                                                                  | 原因                                                                                                                  |
| ----- | ---------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------- |
| 1     | filler 语言门控按上游用 supported_languages 目录约束 `detect_output_language`            | 暂传空列表（无约束检测）                                                                                              | Votype 模型目录无逐语言 supported-languages 元数据，桥接留待 Phase 5 引擎升级时接入                                   |
| 1     | 上游 FillerWordRemoval 完整 UI 开关组件                                                  | 仅 settings 字段 `filler_word_removal_enabled` + `change_filler_word_removal_enabled_setting` 命令，未加设置页 UI     | UI 按总纲约定最小接线；开关可后续补（已补：cf1adc97 加 ToggleSwitch 挂专家模式转录优化组，同批补插入黑名单开关+命令） |
| 1     | 顺带修复 dev 上已存在的 doctest 失败（phonetic_similarity 示例缺 `use`）                 | 已修（1 行）                                                                                                          | 阻塞 `cargo test` 全绿验证，与 Phase 1 无逻辑关联，单独说明                                                           |
| 2     | #1813 mic level 校准按上游常量直接移植                                                   | 不移植常量，仅采纳其自适应 FFT 窗长（CaptureProcessor 内按采样率选窗）                                                | Votype `visualizer.rs` 已深度魔改（双参 feed/显示曲线），上游 -68/-30 dBFS 常量不适用；meter 平直问题留待实测调参     |
| 2     | recorder 重写保留 Votype 全部周期性调试日志（[audio-input]/[waveform]/[audio-spectrum]） | 删除周期性 dump，保留录音起止 [audio-debug] 汇总与首块延迟日志                                                        | 实时安全回调不能日志；消费线程保留同类统计会显著增加移植偏差，按上游结构收敛                                          |
| 2     | auto_enhance（AudioInputEnhancer）留在 cpal 回调内                                       | 移入 CaptureProcessor::process_raw_chunk（消费线程）                                                                  | 上游新架构要求回调 allocation/lock-free；增强属重计算，放消费线程是唯一落点                                           |
| 2     | 同步 `audio_toolkit/bin/cli.rs` 到新 recorder API                                        | 不动（HEAD 即编译不过：3 参 SmoothedVad 旧签名）                                                                      | Cargo.toml `[[bin]]` 已注释，属停用死代码，避免无意义改动                                                             |
| 3     | Windows 延迟渲染路径"只做骨架"                                                           | `paste_tx/windows.rs` 仅返回 Err 的占位桩，调用方自动回退 legacy                                                      | 平台优先级 macOS 先行决策；骨架保持模块结构完整，后续期直接填充 WM_RENDERFORMAT 实现                                  |
| 3     | 依赖按上游直接加 objc2 0.6 三件套                                                        | Votype 直依赖 objc2 0.5→0.6 升级；顺带把 active_window/overlay/clipboard 三处已废弃 `msg_send_id!` 迁移为 `msg_send!` | objc2-app-kit 0.3 解析到 objc2 0.6，避免双版本共存混乱；0.6 下 msg_send_id 全面废弃（11 条告警），迁移为一行级替换    |
| 3     | `bc7facea` PasteDelay 前端上限                                                           | 不移植                                                                                                                | Votype 前端无 PasteDelay 组件（仅存 i18n 残留与 specta 命令），无对应改动点                                           |

## 同步进度总览（截至 2026-09-23 夜，v0.8.2 回望审计后）

**同步位置**：上游 fork 基线（2025-02）→ v0.9.7（2026-09-18）全窗口已覆盖——Phase 1-6 迁移 v0.8.2→v0.9.7 增量（19+ commits，PR zhuzhuyule/Votype#4 base=dev 待合入）；v0.4.0→v0.8.2 及各早期版本特性经 release-notes 逐项回望审计（2026-09-23），确认无重大遗漏。

**回望审计结论**（特性级，v0.3.x→v0.8.2 全部 release notes × 代码 grep 验证）：

- 已具备：历史（删除/限额）、翻译英文、语言选择、自定义词（热词体系+阈值+initial_prompt）、录音静音、尾随空格、禁用粘贴、Apple Intelligence 后处理、自动提交、语言感知 filler、重复词清理、剪贴板输出、UI i18n、overlay（光标显示器/全屏 spaces/后处理状态）、断点续传+sha256+体积显示、环形缓冲+转录前预存、音量/自定义提示音、左右修饰键+fn、修饰键顺序、自启、结构化输出、并行加载模型+VAD、Secure Input。
- 不跟（定位差异）：Linux/Wayland/Nix/Windows 打包项、上游第三方翻译、overlay 流式卡重设计、KeyboardDiagnostic UI。
- 已补三缺口（`c4c79d1c`）：①陈旧引擎守卫（`unload_generation` + 批转录回放比对，镜像 return_engine 规则）②`paste_delay_ms` 被 legacy 粘贴消费（#694；reliable paste 按设计不吃固定延时；设置页滑块未加——涉及并行会话文件 types/settingsStore，挂起）③`recording-error` no_input_device 前端 toast（#945/#1115）。
- 遗留低优先：托盘"复制上次转录/切换模型"（#598/#1002）、后处理专用快捷键（#355）、debug cmd/ctrl+shift+d 热键、Windows paste_tx 实装、#1254 多声道。（原"Polishing 流式相位展示"经核实无需补线：流式 finalize 后回到共享转录流程，后处理阶段已走 `show_llm_processing_overlay` → overlay "llm" 态，`StreamWorkKind::Polishing` 保持预留。）

## 后续同步：Handy `v0.9.8` → `v0.10.0+` 全量适配迁移（`feat/upstream-v010-sync`）

在 `v0.9.7` 基线之上，已完成上游 `cjpais/Handy` 至 `main`（`73cc8579`，含 `v0.9.8`、`v0.10.0` 及后续提交）的全部可适配项移植，并保留 Votype 独有能力（`transcribe-rs` CT-Transformer 标点模型、OpenAI 兼容本地服务、多模型后处理/Review 窗口、智能路由、Skill/Prompt 体系、在线 ASR、`AudioInputEnhancer`）：

- **低/中风险修复、体验增强与系统能力**：
  - 按平台区分 `transcribe-cpp` `metal` 特性（#2340）、English filler 误杀与大小写恢复（#2156、#2157）、`SmoothedVad` pre-roll 与 `validate_shortcut` / `handy-keys` 加固（`7b2a28a3`、#2158、#2327）、`PASTE_LOCK` 跨线程粘贴保护与非阻塞剪贴板命令（#2302）、预检本地模型（#2161）、转录钩子（#930）、TLS 依赖更新（#2432）。
  - 托盘系统语言切换子菜单（#1319）、原生 Anthropic Messages API 支持与截断校验（#2257）、macOS AirPods 防降级（#1991）、外部音视频文件导入/拖放悬浮层与两阶段解码进度（#2315、`815e73f6`）、无障碍标签与重置按钮统一（#2238、#2253）、IME 防误触（#2248）等前端体验改进。
- **推理引擎进程隔离、GGUF VAD 与长音频分段**：
  - 升级 `transcribe-cpp` 至 `0.4`（#2265）并启用 `Feature::Vocabulary` / `RunOptions::vocabulary` 词表提示（#2284）。
  - 引入 `engine_supervisor` 独立 worker 子进程隔离（`src-tauri/src/engine_supervisor/` + `memory.rs`，#2208），避免本地推理异常影响主进程稳定性。
  - 将静音检测迁移为基于 `silero-vad-v6.2-F32.gguf` 与 `cpu_engine` 的 GGUF VAD，移除 `vad-rs`（#2267），同时保留 `transcribe-rs` 的 `punct` 标点模型。
  - 新增 VAD 静音停顿切分与转录拼接模块 `audio_toolkit/chunking.rs`（#2282）及专家设置开关 `LongFormChunking`，同步覆盖离线批转录与实时分段路径。
- **音频采集重构（`handy-recorder` + `rodio 0.23`）**：
  - 替换为 `handy-recorder = "0.1"` 与 `rodio = "0.23.0"`（#2188），重构 `audio_toolkit/audio/sink.rs` 保留 `AudioInputEnhancer` 与首帧跳过，保留 `resampler.rs`（`rubato 0.16.2`）供文件解码使用。
- **Schema v2 模型目录与通用口语语种检测**：
  - 引入 `@handy-computer/models`（`0.2.3`）及 `scripts/sync-catalog.ts`（#2299），升级 `src-tauri/src/catalog/` 至 schema v2（含校验和、镜像回退、`LANGUAGE_DETECTOR` 与 `supported_languages` 元数据），同时保持 Votype 既有 slug 模型 ID 兼容。
  - 新增 `src-tauri/src/language_detection/`（`detector.rs` / `policy.rs` / `speech.rs`）、`PreferredLanguages`、`LanguageDetection` 与 `LanguageSelector` 状态/检测器下载集成（#2331）。
- **全局后台错误与警告通知框架（#2372）**：
  - 新增 `src-tauri/src/notices.rs`、`NoticeStore`、托盘异常置顶项、悬浮窗点击关闭通知横幅，以及页脚 `NoticeChip` / `NoticePanel` 列表（保留 `sonner` 交互提示），覆盖麦克风权限/不可用、录音失败、模型加载失败、转录失败、粘贴失败、后处理降级与文件导入失败。
- **新版引导流程（#2303）**：
  - 重构 `src/components/onboarding/` 为四步引导（`WelcomeStep` 应用语言与常用口语选择 → `PermissionsStep` 窗口聚焦自动复检权限 → `Onboarding` 按口语匹配排序并带进度条的模型下载与按需语种检测器预下载 → `TryStep` 快捷键试说练习），全部基于 `@radix-ui/themes` 原生组件适配。
- **明确不跟进（平台与发行工程差异项）**：Linux / Wayland / Nix / Windows 安装包及签名发布专项脚本。
- **补充同步（`73cc8579..1472087b`）**：
  - 快捷键按事件触发时间判定 Tap/Hold（#2097）；繁简转换改用实际文本字种判断（含标点与日韩过滤，跳过 `ja`/`ko` 语种）；GPU `BackendError` 触发 worker 重建并先原 GPU 重试一次再回退 CPU（#2485）；macOS 权限未授予时请求前调用 `tccutil reset` 清理失效签名授权（#2057）。
  - 麦克风纯数字静音触发 `MicrophoneSilent` 通知（#2486）；空模型选择触发 `NoModelSelected` 通知并跳过空加载（#2418）；接入 `symphonia-adapter-libopus` 支持 `.opus`/`.webm` 语音解码（#2482）；单独标点结果视为空输出（#2434）；升级 `transcribe-cpp` 至 `0.4.2`（#2489）与 `handy-recorder` 至 `0.1.1`；补齐历史重转录后处理全局 60 秒超时兜底（#2407，主链路 `unified_post_process` 已有 20 秒总时限）。
