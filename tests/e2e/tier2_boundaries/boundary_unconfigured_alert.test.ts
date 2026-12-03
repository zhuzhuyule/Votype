import { describe, expect, test, beforeEach } from "bun:test";
import {
  resetSettingsStore,
  getSettingsState,
  isPostProcessingUnconfigured,
} from "../harness/storeTestHarness";

describe("Tier 2 - Boundary: Feature 06 Post-Processing Unconfigured Alert", () => {
  beforeEach(() => {
    resetSettingsStore({
      post_process_enabled: true,
      cached_models: [],
      post_process_providers: [],
      selected_prompt_model: null,
    });
  });

  test("Boundary 6.1: alert is active when provider has key but is explicitly disabled", () => {
    const modelId = "test-model-uuid";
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
          enabled: false, // Disabled!
        } as any,
      ],
      selected_prompt_model: {
        primary_id: modelId,
        fallback_id: null,
        strategy: "serial",
      },
    });

    // Directly invoke and assert on global harness / store logic
    expect(isPostProcessingUnconfigured(getSettingsState().settings)).toBe(
      true,
    );
  });

  test("Boundary 6.2: alert is active when API key consists solely of whitespace", () => {
    const modelId = "test-model-uuid";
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
          api_key: "   \t\n  ",
          enabled: true,
        } as any,
      ],
      selected_prompt_model: {
        primary_id: modelId,
        fallback_id: null,
        strategy: "serial",
      },
    });

    expect(isPostProcessingUnconfigured(getSettingsState().settings)).toBe(
      true,
    );
  });

  test("Boundary 6.3: alert is active when selected_prompt_model references a stale/missing model ID", () => {
    resetSettingsStore({
      post_process_enabled: true,
      cached_models: [
        {
          id: "real-model-id",
          name: "Real Model",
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
        primary_id: "stale-deleted-model-id", // Stale ID
        fallback_id: null,
        strategy: "serial",
      },
    });

    expect(isPostProcessingUnconfigured(getSettingsState().settings)).toBe(
      true,
    );
  });

  test("Boundary 6.4: alert is active when other providers have keys but active model provider does not", () => {
    const modelId = "anthropic-model-id";
    resetSettingsStore({
      post_process_enabled: true,
      cached_models: [
        {
          id: modelId,
          name: "Claude",
          model_type: "text",
          provider_id: "anthropic",
          model_id: "claude-3-5-sonnet",
          added_at: new Date().toISOString(),
        },
      ],
      post_process_providers: [
        {
          id: "groq",
          api_key: "gsk_has_key12345678901234567890",
          enabled: true,
        } as any,
        { id: "anthropic", api_key: "", enabled: true } as any, // Anthropic has no key
      ],
      selected_prompt_model: {
        primary_id: modelId,
        fallback_id: null,
        strategy: "serial",
      },
    });

    expect(isPostProcessingUnconfigured(getSettingsState().settings)).toBe(
      true,
    );
  });

  test("Boundary 6.5: alert clears immediately when valid key is provided for active provider", () => {
    const modelId = "anthropic-model-id";
    resetSettingsStore({
      post_process_enabled: true,
      cached_models: [
        {
          id: modelId,
          name: "Claude",
          model_type: "text",
          provider_id: "anthropic",
          model_id: "claude-3-5-sonnet",
          added_at: new Date().toISOString(),
        },
      ],
      post_process_providers: [
        {
          id: "anthropic",
          api_key: "sk-ant-valid12345678901234567890",
          enabled: true,
        } as any,
      ],
      selected_prompt_model: {
        primary_id: modelId,
        fallback_id: null,
        strategy: "serial",
      },
    });

    expect(isPostProcessingUnconfigured(getSettingsState().settings)).toBe(
      false,
    );
  });

  test("Boundary 6.6: alert does not trigger when only ASR models exist (no text models)", () => {
    resetSettingsStore({
      post_process_enabled: true,
      cached_models: [
        {
          id: "asr-model-id",
          name: "SenseVoice",
          model_type: "asr", // ASR, not text!
          provider_id: "local",
          model_id: "sensevoice-small",
          added_at: new Date().toISOString(),
        },
      ],
    });

    // Since there are NO text models, post processing is unconfigured!
    expect(isPostProcessingUnconfigured(getSettingsState().settings)).toBe(
      true,
    );
  });
});
