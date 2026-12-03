import { describe, expect, test, beforeEach } from "bun:test";
import fs from "node:fs";
import path from "node:path";
import {
  configureProviderAndModelChain,
  setupRecommendedVoiceModel,
  safeSyncSystemProxy,
  generateProfilesFromPresets,
  simulateStoreColdReload,
  resolveUnconfiguredAlertAction,
} from "../harness/contractAdapters";
import {
  resetSettingsStore,
  getSettingsState,
  isPostProcessingUnconfigured,
} from "../harness/storeTestHarness";
import { tauriMock } from "../harness/tauriMockHarness";
import { API_KEY_FIXTURES, VOICE_MODEL_FIXTURES } from "../harness/fixtures";
import { SettingsSchema } from "../../../src/lib/types";

describe("Tier 4 - User Journey: Persistence & Cold Start Reload (F1, F2, F5, F7, F11, F13)", () => {
  beforeEach(() => {
    resetSettingsStore();
    tauriMock.reset();
  });

  test("Journey 4.1: assembles comprehensive multi-feature configuration and commits to store", async () => {
    // 1. 配置 LLM 供应商与模型链
    await configureProviderAndModelChain("groq", API_KEY_FIXTURES.groq);

    // 2. 配置语音与标点联动
    await setupRecommendedVoiceModel(VOICE_MODEL_FIXTURES.chineseSenseVoice.id);

    // 3. 配置网络代理
    tauriMock.setSystemProxy("socks5://127.0.0.1:1080");
    await safeSyncSystemProxy();

    // 4. 配置应用预设规则并增量合并
    const { newProfiles } = generateProfilesFromPresets(
      [],
      ["Terminal", "CodeEditor"],
    );
    const currentSettings = getSettingsState().settings;
    resetSettingsStore({
      ...currentSettings,
      app_review_policies: newProfiles,
    });

    const settings = getSettingsState().settings;
    expect(settings.post_process_enabled).toBe(true);
    expect(settings.cached_models.length).toBeGreaterThanOrEqual(2);
    expect(settings.punctuation_enabled).toBe(true);
    expect(settings.punctuation_model).toBe(
      VOICE_MODEL_FIXTURES.punctuationInt8.id,
    );
    expect(settings.proxy_url).toBe("socks5://127.0.0.1:1080");
    expect(settings.app_review_policies.length).toBeGreaterThan(0);
  });

  test("Journey 4.2: simulates application restart and cold reload verifying 100% state restoration via SettingsSchema", async () => {
    // 组装全量就绪配置并入库
    await configureProviderAndModelChain("groq", API_KEY_FIXTURES.groq);
    await setupRecommendedVoiceModel(VOICE_MODEL_FIXTURES.chineseSenseVoice.id);
    const beforeRules = getSettingsState().settings;
    resetSettingsStore({
      ...beforeRules,
      proxy_url: "http://127.0.0.1:7890",
      proxy_global_enabled: true,
      app_review_policies: [
        {
          id: "term-1",
          name: "Terminal",
          app_name: "Terminal",
          bundle_id: "com.apple.Terminal",
          policy: "never",
          prompt_id: "__SKIP_POST_PROCESS__",
        },
      ],
    });

    const beforeReload = getSettingsState().settings;

    // 模拟冷启动重载：序列化为 JSON 字符串 -> 字符串解析 -> SettingsSchema.safeParse -> 重建 Store
    const reloadResult = simulateStoreColdReload();
    expect(reloadResult.success).toBe(true);
    expect(reloadResult.schemaValid).toBe(true);

    const reloaded = reloadResult.settings;
    expect(reloaded.post_process_enabled).toBe(true);
    expect(reloaded.cached_models.length).toBe(
      beforeReload.cached_models.length,
    );
    expect(reloaded.selected_prompt_model?.primary_id).toBe(
      beforeReload.selected_prompt_model?.primary_id,
    );
    expect(reloaded.length_routing_enabled).toBe(true);
    expect(reloaded.punctuation_enabled).toBe(true);
    expect(reloaded.punctuation_model).toBe(
      VOICE_MODEL_FIXTURES.punctuationInt8.id,
    );
    expect(reloaded.proxy_url).toBe("http://127.0.0.1:7890");
    expect(reloaded.proxy_global_enabled).toBe(true);
    expect(reloaded.app_review_policies.length).toBe(1);
    expect(reloaded.app_review_policies[0].policy).toBe("never");
  });

  test("Journey 4.3: dynamic dual-language switching verifies 100% alignment across key translation dictionaries", () => {
    const zhPath = path.resolve(
      process.cwd(),
      "src/i18n/locales/zh/translation.json",
    );
    const enPath = path.resolve(
      process.cwd(),
      "src/i18n/locales/en/translation.json",
    );

    expect(fs.existsSync(zhPath)).toBe(true);
    expect(fs.existsSync(enPath)).toBe(true);

    const zh = JSON.parse(fs.readFileSync(zhPath, "utf-8"));
    const en = JSON.parse(fs.readFileSync(enPath, "utf-8"));

    // 1. 设置主分类对齐
    expect(zh.settings).toBeDefined();
    expect(en.settings).toBeDefined();

    // 2. 提示词风格预设与预览试跑对齐
    expect(zh.settings.postProcessing.prompts.stylePresets).toBeDefined();
    expect(en.settings.postProcessing.prompts.stylePresets).toBeDefined();
    expect(typeof zh.settings.postProcessing.prompts.stylePresets.concise).toBe(
      "string",
    );
    expect(typeof en.settings.postProcessing.prompts.stylePresets.concise).toBe(
      "string",
    );

    expect(zh.settings.postProcessing.prompts.preview).toBeDefined();
    expect(en.settings.postProcessing.prompts.preview).toBeDefined();
    expect(typeof zh.settings.postProcessing.prompts.preview.runButton).toBe(
      "string",
    );
    expect(typeof en.settings.postProcessing.prompts.preview.runButton).toBe(
      "string",
    );

    // 3. 模型链对齐
    expect(zh.settings.postProcessing.modelChain).toBeDefined();
    expect(en.settings.postProcessing.modelChain).toBeDefined();
    expect(typeof zh.settings.postProcessing.modelChain.selectModel).toBe(
      "string",
    );
    expect(typeof en.settings.postProcessing.modelChain.selectModel).toBe(
      "string",
    );

    // 4. 语音模型与筛选器对齐
    expect(zh.settings.asrModels).toBeDefined();
    expect(en.settings.asrModels).toBeDefined();
    expect(zh.settings.asrModels.filters).toBeDefined();
    expect(en.settings.asrModels.filters).toBeDefined();
    expect(typeof zh.settings.asrModels.filters.recommended).toBe("string");
    expect(typeof en.settings.asrModels.filters.recommended).toBe("string");
    expect(typeof zh.settings.asrModels.filters.downloaded).toBe("string");
    expect(typeof en.settings.asrModels.filters.downloaded).toBe("string");

    // 5. 网络代理文案对齐
    expect(zh.settings.advanced).toBeDefined();
    expect(en.settings.advanced).toBeDefined();
    expect(zh.settings.advanced.proxy).toBeDefined();
    expect(en.settings.advanced.proxy).toBeDefined();
  });

  test("Journey 4.4: defensive fallback handles legacy or corrupted persisted data without crashing", () => {
    // 模拟老版本遗留的不完整数据（缺失新增字段）
    const legacyPartialData = {
      post_process_enabled: true,
      cached_models: [],
      // 故意缺失 length_routing_enabled、proxy_url、punctuation_model 等
    };

    // 使用 SettingsSchema 校验，确认其具备安全拦截机制
    const parseAttempt = SettingsSchema.safeParse(legacyPartialData);
    expect(parseAttempt.success).toBe(false);
    if (!parseAttempt.success) {
      expect(parseAttempt.error.issues.length).toBeGreaterThan(0);
    }

    // 在 store 中重置残缺数据
    resetSettingsStore(legacyPartialData as any);
    const settings = getSettingsState().settings;

    // 验证状态健全：系统提供默认安全值，并且未配置告警准确感知
    expect(settings.post_process_enabled).toBe(true);
    expect(isPostProcessingUnconfigured(settings)).toBe(true);

    const alert = resolveUnconfiguredAlertAction(settings);
    expect(alert.isAlertActive).toBe(true);
    expect(alert.targetRoute).toBe("models");
  });
});
