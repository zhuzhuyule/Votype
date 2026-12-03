import { describe, expect, test, beforeEach } from "bun:test";
import {
  resetSettingsStore,
  getSettingsState,
  isPostProcessingUnconfigured,
} from "../harness/storeTestHarness";
import { resolveUnconfiguredAlertAction } from "../harness/contractAdapters";

describe("Tier 1 - Feature 06: Post-Processing Unconfigured Alert Banner", () => {
  beforeEach(() => {
    resetSettingsStore({
      post_process_enabled: true,
      cached_models: [],
      post_process_providers: [],
      selected_prompt_model: null,
    });
  });

  test("Feature 6.1: alert is active when post_process_enabled is true but cached_models is empty", () => {
    const settings = getSettingsState().settings;
    expect(isPostProcessingUnconfigured(settings)).toBe(true);
  });

  test("Feature 6.2: alert is active when post_process_enabled is true but provider has no API key", () => {
    const modelId = crypto.randomUUID();
    resetSettingsStore({
      post_process_enabled: true,
      cached_models: [
        {
          id: modelId,
          name: "Groq Llama",
          model_type: "text",
          provider_id: "groq",
          model_id: "llama-3.3-70b-versatile",
          added_at: new Date().toISOString(),
        },
      ],
      post_process_providers: [
        {
          id: "groq",
          api_key: "",
          enabled: true,
        } as any,
      ],
      selected_prompt_model: {
        primary_id: modelId,
        fallback_id: null,
        strategy: "serial",
      },
    });

    const settings = getSettingsState().settings;
    expect(isPostProcessingUnconfigured(settings)).toBe(true);
  });

  test("Feature 6.3: alert is dismissed when provider has valid key and model is configured", () => {
    const modelId = crypto.randomUUID();
    resetSettingsStore({
      post_process_enabled: true,
      cached_models: [
        {
          id: modelId,
          name: "Groq Llama",
          model_type: "text",
          provider_id: "groq",
          model_id: "llama-3.3-70b-versatile",
          added_at: new Date().toISOString(),
        },
      ],
      post_process_providers: [
        {
          id: "groq",
          api_key: "gsk_validkey12345678901234567890",
          enabled: true,
        } as any,
      ],
      selected_prompt_model: {
        primary_id: modelId,
        fallback_id: null,
        strategy: "serial",
      },
    });

    const settings = getSettingsState().settings;
    expect(isPostProcessingUnconfigured(settings)).toBe(false);
  });

  test("Feature 6.4: alert is inactive when post_process_enabled is false even if unconfigured", () => {
    resetSettingsStore({
      post_process_enabled: false,
      cached_models: [],
      post_process_providers: [],
    });

    const settings = getSettingsState().settings;
    expect(isPostProcessingUnconfigured(settings)).toBe(false);
  });

  test("Feature 6.5: local providers (ollama, lmstudio) do not require cloud API key to clear alert", () => {
    const modelId = crypto.randomUUID();
    resetSettingsStore({
      post_process_enabled: true,
      cached_models: [
        {
          id: modelId,
          name: "Ollama Llama",
          model_type: "text",
          provider_id: "ollama",
          model_id: "llama3:latest",
          added_at: new Date().toISOString(),
        },
      ],
      post_process_providers: [
        {
          id: "ollama",
          api_key: "",
          enabled: true,
        } as any,
      ],
      selected_prompt_model: {
        primary_id: modelId,
        fallback_id: null,
        strategy: "serial",
      },
    });

    const settings = getSettingsState().settings;
    expect(isPostProcessingUnconfigured(settings)).toBe(false);
  });

  test("Feature 6.6: alert navigates user directly to appropriate settings route based on missing config", () => {
    // Scenario 1: missing text models navigates to models
    resetSettingsStore({
      post_process_enabled: true,
      cached_models: [],
    });
    const missingModelsAction = resolveUnconfiguredAlertAction(
      getSettingsState().settings,
    );
    expect(missingModelsAction.isAlertActive).toBe(true);
    expect(missingModelsAction.targetRoute).toBe("models");

    // Scenario 2: models exist but provider API key is missing navigates to prompts
    const modelId = "test-model-1";
    resetSettingsStore({
      post_process_enabled: true,
      cached_models: [
        {
          id: modelId,
          name: "Groq LLaMA",
          model_type: "text",
          provider_id: "groq",
          added_at: "",
        },
      ],
      post_process_providers: [
        {
          id: "groq",
          api_key: "",
          enabled: true,
        } as any,
      ],
      selected_prompt_model: {
        primary_id: modelId,
        fallback_id: null,
        strategy: "serial",
      },
    });
    const missingKeyAction = resolveUnconfiguredAlertAction(
      getSettingsState().settings,
    );
    expect(missingKeyAction.isAlertActive).toBe(true);
    expect(missingKeyAction.targetRoute).toBe("prompts");
  });
});
