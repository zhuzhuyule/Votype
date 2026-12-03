---
name: "Hex 启发的全链路识别增强、可靠粘贴与极简交互优化"
tags: [vocabulary, ax-snapshot, paste, shortcuts, audio, gpu, ui-simplification]
depends_on: []
estimate: "1-2 days"
---

## 意图

"针对 Votype 当前在「识别准确率与词表上下文」「文本后处理与粘贴稳定性」「设置及高频录入交互复杂度」三方面的体感短板，借鉴 anomalyco/hex 的成熟设计，打通热词与屏幕上下文到局部识别引擎的链路、巩固默认可靠粘贴与快捷键直出/就地改写闭环、补齐低成本硬件体感细节，并在零功能损失的前提下精简设置面板与快速录入交互。"

## 约束

- 遵循 `CLAUDE.md` 运行时红线：禁止在非异步线程直接调用 `tokio::spawn`（统一使用 `tauri::async_runtime::spawn` 或标准线程）；禁止在协调器线程调用 `block_on()`；快捷键注册/注销保持同步。
- 遵循 UI 规范：禁止引入 `@radix-ui/themes` 的 `Card`，统一使用 `src/components/ui/Card.tsx` 与 `SettingsGroup`。
- 屏幕可见文本采词仅用于当次识别与后处理上下文，用完即弃，不落盘、不进历史日志，严格跳过密码框与 Votype 自身窗口，并受节点数/深度/字节/时间四重上限约束。
- 零功能损失原则：原有标签云、拖拽分类、应用子规则、字体和音效细调等功能全部保留，只做视图分层与默认折叠降噪。

## 已定决策

- 本地 ASR 词表注入合并 `HotwordManager` 高优词条、`settings.custom_words` 及当次屏幕临时采词（上限 64 词），并解除与本地模糊纠错的错误互斥。
- macOS 默认开启 `reliable_paste`，旧粘贴路径增加剪贴板内容所有权校验与异步延时恢复；焦点恢复先比对前台 PID，未切换应用时零休眠跳过。
- 新增可选快捷键 `transcribe_raw`（无后处理直出）与 `transform_typed_text`（就地改写已输入文本），默认不绑定按键以免抢占用户热键，并允许清空选配快捷键。
- 词汇表以「极速行内列表」作为默认主视图，原标签云作为第二视图保留；应用规则顶部新增「一键快速添加条」；通用设置将低频外观与音效收拢至折叠区块。

## 边界

### 允许修改

- `src-tauri/src/ax_snapshot.rs`
- `src-tauri/src/managers/hotword.rs`
- `src-tauri/src/managers/transcription.rs`
- `src-tauri/src/managers/audio.rs`
- `src-tauri/src/audio_toolkit/text.rs`
- `src-tauri/src/actions/mod.rs`
- `src-tauri/src/actions/transcribe.rs`
- `src-tauri/src/clipboard.rs`
- `src-tauri/src/tray.rs`
- `src-tauri/src/lib.rs`
- `src-tauri/src/settings.rs`
- `src-tauri/src/shortcut/`
- `src-tauri/src/engine_supervisor/supervisor.rs`
- `src/lib/types.ts`
- `src/stores/settingsStore.ts`
- `src/components/settings/`
- `src/i18n/locales/zh/translation.json`
- `src/i18n/locales/en/translation.json`

### 禁止

- 不破坏现有 SQLite 表结构迁移兼容性。
- 不修改现有 `paste_tx` 底层协议逻辑，仅调整默认开关与上层兜底。

## 排除范围

- 本期暂不引入 `rquickjs` 嵌入式 TypeScript 脚本引擎与会议双轨长录音模块（留待后续专项）。
- 本期暂不改造独立 CLI 子命令体系与只读 MCP 服务端。

## 验收场景

### 1. screen_vocabulary_extraction_and_caps

- **Given**: 屏幕窗口包含驼峰标识符、缩写词、密码输入框内容及常用停用词
- **When**: 调用屏幕专有名词提取逻辑
- **Then**: 提取出驼峰与缩写专有名词且总数不超过 24 个，密码框文本与常用词被忽略

### 2. vocabulary_echo_hallucination_filtered

- **Given**: 本地 ASR 在静音音频上输出了由注入词表拼接而成的文本
- **When**: 进入后处理前的幻觉过滤函数
- **Then**: 该结果被判定为复读幻觉并置为空串，不触发上屏与大模型改写

### 3. reliable_paste_and_focus_skip

- **Given**: 用户停留在目标编辑器且未切换应用窗口
- **When**: 触发直接粘贴流程
- **Then**: 前台 PID 校验命中后跳过 120ms 休眠直接粘贴，并将文本写入内存最近听写缓存

### 4. empty_optional_shortcut_lifecycle

- **Given**: 新增选配快捷键 `transcribe_raw` 与 `transform_typed_text` 默认未绑定
- **When**: 应用启动初始化或用户清空选配快捷键
- **Then**: 不报错、不注册空键位，已有主快捷键正常运行

### 5. quick_inline_vocabulary_and_app_rule

- **Given**: 用户在设置界面打开词汇表或应用规则页
- **When**: 在极速列表中行内输入词条与别名并回车，或在应用规则顶部条选择应用与模式添加
- **Then**: 无需打开弹窗或二级面板即可完成节点创建与防抖保存，且仍可切回完整视图

## 实施偏差

| 原计划                                                             | 实际实现                                                                                          | 原因                                                                      |
| ------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------- |
| `capture_screen_vocabulary` 直接在 ASR 与 LLM 热词收集链路按需抓取 | 增加 15 秒瞬时内存缓存 `capture_screen_vocabulary_cached`（仅提取并缓存去重后的词表片段，不落盘） | 避免同一次转录流水线中 ASR 与后处理阶段重复执行一次前台窗口辅助功能树遍历 |
| 托盘 `paste_last_dictation` 直接调用粘贴逻辑                       | 封装异步派发函数 `paste_last_dictation_async`，在独立线程执行模拟粘贴与恢复                       | 防止托盘菜单回调阻塞主事件循环；保留共享异步逻辑的同时不阻塞桌面 UI       |
| `VotypeShortcut` 为非分组单列快捷键列表                            | 为设置页提供 `grouped` 分组视图，保留原生行布局并新增“点击设置”与“清除”操作（仅用于选配快捷键）   | 让 8 个快捷键分组清晰且支持空绑定与一键解绑                               |
