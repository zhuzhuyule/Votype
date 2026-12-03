import { describe, expect, test, beforeEach } from "bun:test";
import { invoke } from "@tauri-apps/api/core";
import {
  detectProviderFromApiKey,
  configureProviderAndModelChain,
  executePromptPreview,
  applyPromptStylePreset,
  resolveUnconfiguredAlertAction,
} from "../harness/contractAdapters";
import {
  resetSettingsStore,
  getSettingsState,
  isPostProcessingUnconfigured,
} from "../harness/storeTestHarness";
import { tauriMock } from "../harness/tauriMockHarness";
import { API_KEY_FIXTURES, PROMPT_STYLE_PRESETS } from "../harness/fixtures";

describe("Tier 3 - Cross-Feature: LLM Chain, Preview & Alert (F1, F2, F3, F4, F6)", () => {
  beforeEach(() => {
    resetSettingsStore({
      post_process_enabled: true,
      post_process_providers: [],
      cached_models: [],
      selected_prompt_model: null,
      length_routing_short_model: null,
      length_routing_long_model: null,
      length_routing_enabled: false,
    });
    tauriMock.reset();
  });

  test("Cross 1.1: key sniffing registers provider and configured model chain clears unconfigured alert banner", async () => {
    // 初始状态：已启用后处理但未配置任何模型与服务商
    expect(isPostProcessingUnconfigured(getSettingsState().settings)).toBe(
      true,
    );
    const alertBefore = resolveUnconfiguredAlertAction(
      getSettingsState().settings,
    );
    expect(alertBefore.isAlertActive).toBe(true);
    expect(alertBefore.targetRoute).toBe("models");

    // 用户粘贴 Groq Key，智能嗅探到 groq
    const sniffed = detectProviderFromApiKey(API_KEY_FIXTURES.groq);
    expect(sniffed).toBe("groq");

    // 保存提供商配置并配置模型链
    await configureProviderAndModelChain(sniffed!, API_KEY_FIXTURES.groq);

    const settings = getSettingsState().settings;
    expect(settings.cached_models.length).toBeGreaterThanOrEqual(2);
    expect(settings.selected_prompt_model?.primary_id).toBeDefined();
    expect(settings.length_routing_enabled).toBe(true);
    expect(
      settings.post_process_providers.find((p) => p.id === "groq")?.enabled,
    ).toBe(true);

    // 状态级联：告警横幅立即解除
    expect(isPostProcessingUnconfigured(settings)).toBe(false);
    const alertAfter = resolveUnconfiguredAlertAction(settings);
    expect(alertAfter.isAlertActive).toBe(false);
    expect(alertAfter.targetRoute).toBeNull();
  });

  test("Cross 1.2: auto-assigned model chain propagates directly into live preview test run IPC", async () => {
    await configureProviderAndModelChain(
      "anthropic",
      API_KEY_FIXTURES.anthropic,
    );

    const settings = getSettingsState().settings;
    const primaryId = settings.selected_prompt_model?.primary_id;
    const primaryModel = settings.cached_models.find((m) => m.id === primaryId);
    expect(primaryModel).toBeDefined();
    expect(primaryModel?.provider_id).toBe("anthropic");

    // 试跑就地调用
    tauriMock.setPromptRunResult({
      content: "优化后的文本",
      duration_ms: 145,
      total_tokens: 32,
    });

    const result = await executePromptPreview({
      inputText: "用户口述样例",
      instructions: "修正语病并精炼",
      modelId: primaryModel!.model_id,
      providerId: primaryModel!.provider_id,
      temperature: 0.7,
    });

    expect(result.content).toBe("优化后的文本");
    expect(result.duration_ms).toBe(145);
    expect(result.total_tokens).toBe(32);

    const call = tauriMock.getLastCall("test_post_process_prompt_run");
    expect(call?.args.modelId).toBe(primaryModel!.model_id);
    expect(call?.args.providerId).toBe("anthropic");
    expect(call?.args.temperature).toBe(0.7);
  });

  test("Cross 1.3: prompt style preset combines with base prompt for live preview execution", async () => {
    await configureProviderAndModelChain("openai", API_KEY_FIXTURES.openaiProj);

    const formalPreset = PROMPT_STYLE_PRESETS.find((p) => p.id === "formal")!;
    expect(formalPreset).toBeDefined();

    const basePrompt = "保持语气诚恳客观。";
    const combinedPrompt = applyPromptStylePreset(
      formalPreset.directive,
      basePrompt,
    );

    expect(combinedPrompt).toContain(formalPreset.directive);
    expect(combinedPrompt).toContain(basePrompt);

    await executePromptPreview({
      inputText: "关于项目进度汇报内容",
      instructions: combinedPrompt,
    });

    const call = tauriMock.getLastCall("test_post_process_prompt_run");
    expect(call?.args.instructions).toBe(combinedPrompt);
    expect(call?.args.instructions).toContain(formalPreset.directive);
  });

  test("Cross 1.4: provider disabling or key wipe reactivates unconfigured alert with prompt routing", async () => {
    // 准备已配置好的 OpenAI 环境
    await configureProviderAndModelChain("openai", API_KEY_FIXTURES.openaiProj);
    const configuredSettings = getSettingsState().settings;
    expect(isPostProcessingUnconfigured(configuredSettings)).toBe(false);

    // 用户将该 Provider 禁用 (enabled = false)，但保留已有 cached models
    resetSettingsStore({
      post_process_enabled: true,
      cached_models: configuredSettings.cached_models,
      selected_prompt_model: configuredSettings.selected_prompt_model,
      post_process_providers: [
        {
          id: "openai",
          name: "OpenAI",
          api_key: API_KEY_FIXTURES.openaiProj,
          enabled: false,
        },
      ],
    });

    // 告警应重新激活，且因为已经有 cached text models，targetRoute 指向 prompts
    const settings = getSettingsState().settings;
    expect(isPostProcessingUnconfigured(settings)).toBe(true);
    const alert = resolveUnconfiguredAlertAction(settings);
    expect(alert.isAlertActive).toBe(true);
    expect(alert.targetRoute).toBe("prompts");
  });

  test("Cross 1.5: invalid API key or empty model chain fails inference and keeps unconfigured alert", async () => {
    const invalidSniffed = detectProviderFromApiKey("invalid_random_key_12345");
    expect(invalidSniffed).toBeNull();

    // 模拟空模型链时发起预览试跑抛错
    tauriMock.setPromptRunError(
      new Error("No available model configured for inference"),
    );

    expect(
      executePromptPreview({
        modelId: "non-existent-model",
        providerId: "unknown",
      }),
    ).rejects.toThrow("No available model configured for inference");

    const settings = getSettingsState().settings;
    const alert = resolveUnconfiguredAlertAction(settings);
    expect(alert.isAlertActive).toBe(true);
    expect(alert.targetRoute).toBe("models");
  });
});
