import { describe, expect, test, beforeEach } from "bun:test";
import {
  detectProviderFromApiKey,
  configureProviderAndModelChain,
  executePromptPreview,
  applyPromptStylePreset,
  resolveUnconfiguredAlertAction,
  isPostProcessingUnconfigured,
} from "../harness/contractAdapters";
import {
  resetSettingsStore,
  getSettingsState,
} from "../harness/storeTestHarness";
import { tauriMock } from "../harness/tauriMockHarness";
import { API_KEY_FIXTURES, PROMPT_STYLE_PRESETS } from "../harness/fixtures";

describe("Tier 4 - User Journey: Onboarding LLM Setup (F1, F2, F3, F4, F6, F13)", () => {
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

  test("Journey 1.1: displays unconfigured alert banner guiding new user directly to models setup", () => {
    const settings = getSettingsState().settings;
    expect(isPostProcessingUnconfigured(settings)).toBe(true);

    const alertAction = resolveUnconfiguredAlertAction(settings);
    expect(alertAction.isAlertActive).toBe(true);
    expect(alertAction.targetRoute).toBe("models");
  });

  test("Journey 1.2: pastes API key with whitespace, triggers intelligent sniffing and registers provider", async () => {
    const rawApiKey = `  \n ${API_KEY_FIXTURES.groq} \t `;
    const detectedProvider = detectProviderFromApiKey(rawApiKey);
    expect(detectedProvider).toBe("groq");

    // 用户确认服务商并保存配置
    resetSettingsStore({
      post_process_enabled: true,
      post_process_providers: [
        {
          id: detectedProvider!,
          name: "Groq",
          api_key: rawApiKey.trim(),
          enabled: true,
        },
      ],
    });

    const settings = getSettingsState().settings;
    expect(settings.post_process_providers.length).toBe(1);
    expect(settings.post_process_providers[0].id).toBe("groq");
    expect(settings.post_process_providers[0].api_key).toBe(
      API_KEY_FIXTURES.groq,
    );
    expect(settings.post_process_providers[0].enabled).toBe(true);
  });

  test("Journey 1.4: dismisses alert banner, injects style preset pill and executes live preview test run", async () => {
    // 前置：完成 Groq 供应商与推荐模型链配置
    await configureProviderAndModelChain("groq", API_KEY_FIXTURES.groq);

    // 状态级联：未配置告警消除
    const settings = getSettingsState().settings;
    expect(isPostProcessingUnconfigured(settings)).toBe(false);
    const alertAction = resolveUnconfiguredAlertAction(settings);
    expect(alertAction.isAlertActive).toBe(false);
    expect(alertAction.targetRoute).toBeNull();

    // 用户在提示词配置页点击“精简”药丸
    const concisePreset = PROMPT_STYLE_PRESETS.find((p) => p.id === "concise")!;
    expect(concisePreset).toBeDefined();

    const styledPrompt = applyPromptStylePreset(concisePreset.directive, "");
    expect(styledPrompt).toContain("请精简以下口述内容");

    // 预设备用大模型推理响应
    tauriMock.setPromptRunResult({
      content: "今天上午开会讨论了需求，下午排期。",
      duration_ms: 168,
      total_tokens: 28,
    });

    // 用户点击就地试跑预览
    const previewResult = await executePromptPreview({
      inputText: "嗯那个...今天上午开会讨论了需求，然后下午开始排期。",
      instructions: styledPrompt,
    });

    expect(previewResult.content).toBe("今天上午开会讨论了需求，下午排期。");
    expect(previewResult.duration_ms).toBe(168);
    expect(previewResult.total_tokens).toBe(28);

    // 审计就地试跑 IPC 发送参数
    const lastRunCall = tauriMock.getLastCall("test_post_process_prompt_run");
    expect(lastRunCall).toBeDefined();
    expect(lastRunCall?.args.instructions).toContain("请精简以下口述内容");
    expect(lastRunCall?.args.inputText).toContain("今天上午开会讨论了需求");
  });
});
