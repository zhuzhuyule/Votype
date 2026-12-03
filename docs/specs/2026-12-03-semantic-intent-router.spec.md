---
name: "语义意图路由前哨（双后端支持 + 实时概率测试）"
tags: [routing, semantic-router, embeddings, classify, post-processing]
depends_on: []
estimate: "0.5d"
---

## 意图

"为 Votype 的智能动作路由（PassThrough / LitePolish / FullPolish）增加一层可插拔的语义意图分类前哨：统一抽象分类后端，第一阶段支持自定义 `/classify` 接口与标准 OpenAI `/v1/embeddings`（客户端多例句质心相似度 + 概率归一化）用于低成本实测效果，并提供实时概率测试面板与防御式置信度兜底；同时预留第二阶段按需下载本地 ONNX 小模型的扩展接口。"

## 约束

- `AppSettings` 新增字段必须使用 `#[serde(default)]`，保持 `settings_store.json` 100% 向后兼容。
- 语义路由为**纯加速前哨**：超时（默认 1500ms）、网络错误、或置信度/margin 未达阈值（`decided == false`）时，必须无感回退至原有 `intent_model` LLM 路由，绝不阻断语音转写主链路。
- 遵循 `semantic-intent-routing` 规范：使用多例句字典（每类 7~9 句中英多样样本）构建质心，禁止单词/单句标签；对纯语气词或低 margin 输入采取保守兜底。
- 前端严格遵守自定义 `ui/Card` 规范与 Radix 整数 `gap` 规范（严禁小数 `gap`），补齐 `zh`/`en` 双语 i18n。

## 已定决策

- **聚合单结构体 `SemanticRouterConfig`**：通过单个结构体与单个保存命令 `change_semantic_router_setting` 管理全部语义路由参数（`backend`、`endpoint_url`、`api_key`、`model_id`、`min_confidence`、`min_margin`、`timeout_ms`），避免碎片化命令膨胀。
- **第一阶段同时支持 `classify_http` 与 `open_ai_embeddings` 双远程后端，并预留 `local_onnx` 枚举**：
  - `classify_http`：直接对接 `/classify/v1/classify` 类自定义语义分类服务（发送 `text` + `candidates` 多例句字典）。
  - `open_ai_embeddings`：对接任意 OpenAI 兼容 `/v1/embeddings` 服务（含用户现有 AutoGateway / Magpie / 第三方服务商），启动后首次批量计算并缓存三类质心向量，后续每次输入仅需单次 embedding + 余弦相似度 + 温度缩放 softmax 概率。
  - `local_onnx`：预留枚举位，待阶段一验证效果达标后无缝接入本地按需下载的 ONNX 模型。
- **UI 集成位置**：集成在「后处理 → 分流与路由设置」折叠面板内，并提供独立「实时分类测试」输入条，即时展示 `pass_through` / `lite_polish` / `full_polish` 三个类别的概率进度条、margin、直出/回退决策结果与耗时（ms）。

## 边界

### 允许修改

- `src-tauri/src/semantic_router.rs`（新增：统一分类引擎、质心缓存、双后端实现与单元测试）
- `src-tauri/src/settings.rs`（新增 `SemanticRouterBackend`、`SemanticRouterConfig` 及 `AppSettings.semantic_router`）
- `src-tauri/src/actions/post_process/routing.rs`（在 `execute_smart_action_routing` 头部接入语义路由快通道与回退）
- `src-tauri/src/shortcut/settings_cmds.rs`（新增 `change_semantic_router_setting`）
- `src-tauri/src/shortcut/test_cmds.rs`（新增 `test_semantic_router_classify`）
- `src-tauri/src/lib.rs`（声明 `pub mod semantic_router;` 并注册上述两个 Tauri 命令）
- `src/bindings.ts`（同步新增类型）
- `src/stores/settingsStore.ts`（映射 `semantic_router` 更新器）
- `src/components/settings/post-processing/SemanticRouterSection.tsx`（新增：配置表单 + 一键复用现有供应商 + 实时概率测试面板）
- `src/components/settings/post-processing/PostProcessingPanel.tsx`（在展开的「分流与路由设置」中挂载 `SemanticRouterSection`）
- `src/i18n/locales/zh/translation.json`
- `src/i18n/locales/en/translation.json`

### 禁止

- 禁止破坏原有 `intent_model` LLM 路由逻辑与超时兜底机制。
- 禁止在本期强行引入新的重型 Rust 模型下载或 ONNX 运行时依赖（留待阶段二验证通过后推进）。
- 禁止在前端使用 `@radix-ui/themes` `Card` 或非法小数 `gap`。

## 排除范围

- 本期不包含本地 ONNX 模型文件下载与推理实现（仅预留枚举与架构接口）。
- 本期不改造 Skill 自动匹配路由器（聚焦动作分级验证）。

## 验收场景

### 1. happy_path_embeddings_classification_and_centroid_cache

- **Given**: 语义路由设置为 `open_ai_embeddings`，填写可用 `/v1/embeddings` 端点与模型 ID
- **When**: 首次调用 `test_semantic_router_classify` 输入 `"好的收到"`
- **Then**: 批量计算并缓存 3 类多例句质心向量，返回按概率降序排列的 3 项结果（总和≈1.0）、`confidence`、`margin`、`duration_ms`，若超过阈值则 `decided = true`

### 2. happy_path_classify_http_direct_routing

- **Given**: 语义路由设置为 `classify_http` 且返回高置信度 `pass_through`（`confidence >= min_confidence` 且 `margin >= min_margin`）
- **When**: 触发语音后处理智能路由 `execute_smart_action_routing`
- **Then**: 直接短路返回 `IntentDecision { action: PassThrough, provider_id: "semantic_router", ... }`，跳过远程 LLM `intent_model` 调用

### 3. error_path_timeout_or_unreachable_fallback

- **Given**: 语义路由已启用但目标端点不可达或超过 `timeout_ms`
- **When**: 触发语音后处理智能路由
- **Then**: 记录警告日志并无感回退至原有 LLM `intent_model` 路由，语音输出链路不报错、不阻塞

### 4. edge_case_low_margin_or_filler_word_conservative_fallback

- **Given**: 分类结果 Top1 与 Top2 差值 `margin < min_margin`，或输入为纯语气词（如 `"呃"`、`"嗯"`）
- **When**: 执行语义分类决策
- **Then**: 不允许直判 `pass_through`；低置信/低 margin 标记 `decided = false` 并附 `fallback_reason`，回退至 LLM 路由

## 实施偏差

> 功能完成后填写。记录实际实现与 spec 的差异。

| 原计划                   | 实际实现                                                                            | 原因                                                                                     |
| ------------------------ | ----------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------- |
| 仅更新 `src/bindings.ts` | 同步在 `src/lib/types.ts` 的 `SettingsSchema` 中新增 `semantic_router` Zod 校验字段 | 前端 `useSettings` 强类型消费 `SettingsSchema` 推断类型，需同步扩展以通过 `tsc` 严格检查 |
