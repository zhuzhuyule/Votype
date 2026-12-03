---
name: "统一模型工作台与设置页职责收敛"
tags: [ui, ux, models, post-processing, acp, settings]
depends_on: []
estimate: "0.5d"
---

## 意图

"将 Votype 的『模型』设置页从错误的『在线/本地』物理分栏重构为『顶部当前生效双引擎卡 + 下方语音识别 (ASR) / 文本处理 (LLM) 职责分栏』，实现查看、添加、一键切换闭环；按协议裁剪本地 ACP 表单冗余项，并将『后处理』页中的重复模型选择器收归『模型』页，消除跨页割裂。"

## 约束

- 遵循 `CLAUDE.md` UI 组件规范：必须使用 `@/components/ui/Card` 与 `SettingsGroup`，严禁从 `@radix-ui/themes` 导入 `Card`。
- 默认浅色/明皮视觉基调，极简克制，禁止嵌套双滚动条与写死固定显示数量，提供商筛选采用自适应换行或弹性布局。
- **零破坏既有能力**：完整保留粘贴 API Key 自动嗅探服务商、多 Key 列表与轮询、自定义 Header、模型思考开关/采样参数编辑、单模型测试推理、多模型对比及底部 `Footer` (`ModelSelector`) 状态同步。
- 保持左侧 `Sidebar` 一级菜单顺序与 `Cmd/Ctrl + 1~9` 快捷键不变。
- 所有新增用户可见文案必须补齐 `zh` / `en` 双语 i18n 键值，不破坏 `bun i18n:check`。

## 已定决策

- **模型页顶层结构采用「顶部双引擎生效卡 + 下方 ASR / LLM 双职责 Tab」**
  - 原因：用户核心高频诉求是「看清当前语音转文字和文本润色分别用谁，并一键切换」，而非关心模型物理上跑在本地还是云端（尤其本地 ACP 与 Apple Intelligence 属于本地 LLM，云端 SenseVoice/Whisper API 属于在线 ASR）。
- **模型卡片支持就地一键启用**
  - 原因：消除「在模型页添加入库，却要去左下角 Footer 或隔壁后处理页启用」的跨页面割裂。LLM 卡片直接提供「设为主模型」动作与「当前主模型」徽章；离线与云端 ASR 卡片均提供一键「启用」动作与「当前生效」状态。
- **提供商连接配置默认折叠为紧凑状态条，并按协议动态裁剪表单**
  - 原因：2100+ 行的 `ApiSettings` 常驻首屏严重挤压模型浏览空间；且 `api_format === "acp"` 无需 API Key、`/models` 路径、`/v1` 警告和代理开关，裁剪后只保留 CLI 地址、协议选择与模型同步。
- **收敛「后处理」页职责，模型选择收归「模型」页**
  - 原因：避免两个一级菜单重复维护同一套模型链选择器。`PostProcessingPanel` 精简为「后处理总开关 + 智能路由开关 + 上下文注入开关 + 当前生效模型只读晶片（点击一键跳至模型页）」，首屏让位给核心的 Skill/Prompt 编辑器。

## 边界

### 允许修改

- `src/App.tsx`（监听内部跨栏目跳转事件 `votype:navigate-section`）
- `src/components/settings/ModelsSettings.tsx`
- `src/components/settings/models/ActiveEnginesOverview.tsx`（新增：顶部 ASR + LLM 双引擎生效控制台）
- `src/components/settings/asr-models/AsrModelsSettings.tsx`
- `src/components/settings/asr-models/components/ModelCard.tsx`
- `src/components/settings/asr-models/components/ModelGroup.tsx`
- `src/components/settings/post-processing/ModelsConfiguration.tsx`
- `src/components/settings/post-processing/ModelConfigurationPanel.tsx`
- `src/components/settings/post-processing/ApiSettings.tsx`
- `src/components/settings/post-processing/PostProcessingPanel.tsx`
- `src/i18n/locales/zh/translation.json`
- `src/i18n/locales/en/translation.json`

### 禁止

- 禁止修改后端 `AppSettings` 持久化字段结构（保持 `settings_store.json` 100% 向后兼容）。
- 禁止删除底部 `Footer` 的快捷 `ModelSelector`（保留全局状态栏快捷入口，仅保证两边状态双向实时同步）。
- 禁止更改 `Sidebar.tsx` 的 `SECTION_ORDER` 与快捷键映射。

## 排除范围

- 本次不合并或重排左侧 `Sidebar` 的 10 个一级菜单。
- 本次不重写 `AddModelDialog` 的模型拉取底层接口与 `PromptsConfiguration` 的 Skill 编辑器内部逻辑。

## 验收场景

### 1. happy_path_switch_asr_and_llm_in_one_place

- **Given**: 用户已下载至少 1 个离线 ASR 模型，并已添加至少 2 个 LLM 文本模型（含云端或本地 ACP）
- **When**: 用户打开左侧「模型」页，在顶部双引擎卡直接切换语音识别模型或文本主模型，或在下方模型卡片点击「设为主模型 / 启用」
- **Then**: 当前生效模型立即更新并持久化，卡片「当前生效」徽章与底部 `Footer` 状态栏实时同步，无需跳转其它页面

### 2. happy_path_acp_provider_clean_form

- **Given**: 用户在「模型 → 文本处理 → 服务商」中选择或添加 `Antigravity (ACP)`（`api_format = "acp"`）
- **When**: 展开该服务商配置面板
- **Then**: 界面不显示 API Key 列表、`/models` 路径输入框、`/v1` 缺失黄条警告及代理开关，仅展示 CLI 目标地址（如 `acp://agy`）、协议格式与模型同步操作

### 3. happy_path_post_processing_jump_to_models

- **Given**: 用户位于左侧「后处理」页且后处理开关处于开启状态
- **When**: 查看顶部全局配置栏并点击当前模型晶片旁的「切换模型」按钮
- **Then**: 页面不再渲染冗余的大块模型选择面板，且点击按钮后平滑跳转至「模型」页的文本处理区域

### 4. error_path_unconfigured_provider_auto_expand

- **Given**: 用户新添加了一个尚未添加任何模型的自定义云端服务商
- **When**: 切换到该服务商筛选标签
- **Then**: 服务商连接配置区自动展开提示填写 Base URL / API Key 并拉取模型，不会因默认折叠让新用户迷失入口

### 5. edge_case_online_and_offline_asr_mutual_sync

- **Given**: 当前正处于在线云端 ASR 模式（`online_asr_enabled = true`）
- **When**: 用户在「模型 → 语音识别」的离线模型卡片上点击「启用」某个已下载本地模型
- **Then**: 自动关闭 `online_asr_enabled` 并调用 `select_model` 激活该离线模型，不会出现本地与云端同时显示激活的冲突状态

## 实施偏差

> 功能完成后填写。记录实际实现与 spec 的差异。

| 原计划                                            | 实际实现                                                                                                                                                                                        | 原因                                                                                                                    |
| ------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| 离线 ASR 激活调用 `select_model`                  | 统一调用后端真实命令 `invoke("set_active_model", { modelId })` 并衔接 `refreshSettings()`                                                                                                       | 后端实际注册命令位于 `src-tauri/src/commands/models.rs:57`，需该命令触发 `model-state-changed` 与底部 `Footer` 双向同步 |
| `OnlineAsrSection` 仅展示启用与测速               | 额外补齐 `EditModelDialog` 编辑与 `removeCachedModel` 二次确认删除                                                                                                                              | LLM 列表收敛为 `["text", "other"]` 后，需保证云端 ASR 的编辑/删卡能力 0 回归                                            |
| 仅使用原有 26 个 `settings.modelsWorkbench.*` key | 扩展至 37 个双语同步的 `settings.modelsWorkbench.*` key                                                                                                                                         | 覆盖顶部双引擎卡、离线/云端互斥状态提示及后处理摘要栏全部可见文案                                                       |
| 顶部双卡下方保留 `SegmentedControl` 分栏条        | 最终演进为「底座极简 + 编排归位」：模型页顶部改为 36px 轻薄双 Tab（`asr` 单行状态条+语音库 / `llm` 直入胶囊与卡片网格），后处理流水线编排归位至 `PostProcessingPanel` 单行控制条 + 按需展开面板 | 彻底消除 260px 不对称巨型双卡与上下割裂，模型页纯管供给与默认，后处理页原地选槽位不挡 Skill 编辑器                      |
| 供应商采用「内联折叠状态条 + 展开表单」           | 改为「单行自适应胶囊筛选栏 + 紧凑上下文条 + 独立配置弹窗」，并彻底清除后端幽灵内置供应商                                                                                                        | 消除双层服务商选择割裂与删完供应商后 OpenRouter 幽灵弹出的根因 Bug                                                      |
