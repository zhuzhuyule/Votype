import { describe, expect, it } from "bun:test";
import { isPostProcessUnconfigured } from "../src/components/settings/post-processing/postProcessStatus";
import type { Settings } from "../src/lib/types";

describe("postProcessStatus > isPostProcessUnconfigured", () => {
  const baseSettings: Partial<Settings> = {
    post_process_enabled: true,
    post_process_provider_id: "openai",
    post_process_providers: [
      {
        id: "openai",
        label: "OpenAI",
        base_url: "https://api.openai.com/v1",
        builtin: true,
        deletable: false,
        allow_base_url_edit: false,
        models_endpoint: null,
        supports_structured_output: false,
        api_format: "open_ai",
        kind: "openai_compatible",
        use_proxy: true,
      },
    ],
    post_process_api_keys: {
      openai: [{ key: "sk-proj-test1234567890", enabled: true, label: null }],
    },
    cached_models: [
      {
        id: "uuid-gpt-4o",
        name: "GPT-4o",
        model_type: "text",
        provider_id: "openai",
        model_id: "gpt-4o",
        added_at: "2026-01-01",
        is_thinking_model: false,
      },
    ],
    selected_prompt_model: {
      primary_id: "uuid-gpt-4o",
      fallback_id: null,
      strategy: "serial",
    },
    multi_model_post_process_enabled: false,
  };

  it("returns false when settings is null", () => {
    expect(isPostProcessUnconfigured(null)).toBe(false);
  });

  it("returns false when post_process_enabled is false", () => {
    const settings = {
      ...baseSettings,
      post_process_enabled: false,
    } as Settings;
    expect(isPostProcessUnconfigured(settings)).toBe(false);
  });

  it("returns false when properly configured", () => {
    expect(isPostProcessUnconfigured(baseSettings as Settings)).toBe(false);
  });

  it("returns true when selected model is missing from cached text models", () => {
    const settings = {
      ...baseSettings,
      cached_models: [],
    } as Settings;
    expect(isPostProcessUnconfigured(settings)).toBe(true);
  });

  it("returns true when selected_prompt_model is null", () => {
    const settings = {
      ...baseSettings,
      selected_prompt_model: null,
    } as Settings;
    expect(isPostProcessUnconfigured(settings)).toBe(true);
  });

  it("returns true when API keys list is empty or disabled", () => {
    const settings = {
      ...baseSettings,
      post_process_api_keys: {
        openai: [
          { key: "sk-proj-test1234567890", enabled: false, label: null },
        ],
      },
    } as Settings;
    expect(isPostProcessUnconfigured(settings)).toBe(true);
  });

  it("returns false for apple_intelligence when local model is selected without API keys", () => {
    const settings = {
      ...baseSettings,
      post_process_provider_id: "apple_intelligence",
      cached_models: [
        {
          id: "apple-intel-model",
          name: "System",
          model_type: "text",
          provider_id: "apple_intelligence",
          model_id: "apple_intelligence_default",
          added_at: "2026-01-01",
        },
      ],
      selected_prompt_model: {
        primary_id: "apple-intel-model",
        fallback_id: null,
        strategy: "serial",
      },
      post_process_api_keys: {},
    } as Settings;
    expect(isPostProcessUnconfigured(settings)).toBe(false);
  });

  it("returns true when active is apple_intelligence but selected model is cloud without API key", () => {
    const settings = {
      ...baseSettings,
      post_process_provider_id: "apple_intelligence",
      cached_models: [
        {
          id: "uuid-deepseek",
          name: "DeepSeek",
          model_type: "text",
          provider_id: "deepseek",
          model_id: "deepseek-chat",
          added_at: "2026-01-01",
        },
      ],
      selected_prompt_model: {
        primary_id: "uuid-deepseek",
        fallback_id: null,
        strategy: "serial",
      },
      post_process_api_keys: {
        deepseek: [],
      },
    } as Settings;
    expect(isPostProcessUnconfigured(settings)).toBe(true);
  });

  it("returns true when active is openai but selected model is custom without base_url", () => {
    const settings = {
      ...baseSettings,
      post_process_provider_id: "openai",
      post_process_providers: [
        {
          id: "custom",
          label: "Custom",
          base_url: "",
          builtin: true,
          deletable: false,
          allow_base_url_edit: true,
          models_endpoint: null,
          supports_structured_output: false,
          api_format: "open_ai",
          kind: "openai_compatible",
          use_proxy: true,
        },
      ],
      cached_models: [
        {
          id: "uuid-custom-model",
          name: "Custom Model",
          model_type: "text",
          provider_id: "custom",
          model_id: "my-model",
          added_at: "2026-01-01",
        },
      ],
      selected_prompt_model: {
        primary_id: "uuid-custom-model",
        fallback_id: null,
        strategy: "serial",
      },
      post_process_api_keys: {
        custom: [{ key: "any-key", enabled: true, label: null }],
      },
    } as Settings;
    expect(isPostProcessUnconfigured(settings)).toBe(true);
  });

  it("returns false for custom provider pointing to localhost without API key", () => {
    const settings = {
      ...baseSettings,
      post_process_provider_id: "custom",
      post_process_providers: [
        {
          id: "custom",
          label: "Custom",
          base_url: "http://localhost:11434/v1",
          builtin: true,
          deletable: false,
          allow_base_url_edit: true,
          models_endpoint: null,
          supports_structured_output: false,
          api_format: "open_ai",
          kind: "openai_compatible",
          use_proxy: true,
        },
      ],
      cached_models: [
        {
          id: "uuid-ollama-model",
          name: "Ollama Llama",
          model_type: "text",
          provider_id: "custom",
          model_id: "llama3",
          added_at: "2026-01-01",
        },
      ],
      selected_prompt_model: {
        primary_id: "uuid-ollama-model",
        fallback_id: null,
        strategy: "serial",
      },
      post_process_api_keys: {
        custom: [],
      },
    } as Settings;
    expect(isPostProcessUnconfigured(settings)).toBe(false);
  });

  it("returns true for custom provider without base_url", () => {
    const settings = {
      ...baseSettings,
      post_process_provider_id: "custom",
      post_process_providers: [
        {
          id: "custom",
          label: "Custom",
          base_url: "   ",
          builtin: true,
          deletable: false,
          allow_base_url_edit: true,
          models_endpoint: null,
          supports_structured_output: false,
          api_format: "open_ai",
          kind: "openai_compatible",
          use_proxy: true,
        },
      ],
      post_process_api_keys: {
        custom: [{ key: "any-key", enabled: true, label: null }],
      },
    } as Settings;
    expect(isPostProcessUnconfigured(settings)).toBe(true);
  });

  it("handles multi-model post process mode correctly", () => {
    const settings = {
      ...baseSettings,
      multi_model_post_process_enabled: true,
      multi_model_selected_ids: [],
    } as Settings;
    expect(isPostProcessUnconfigured(settings)).toBe(true);

    const validMultiSettings = {
      ...baseSettings,
      multi_model_post_process_enabled: true,
      multi_model_selected_ids: ["uuid-gpt-4o"],
    } as Settings;
    expect(isPostProcessUnconfigured(validMultiSettings)).toBe(false);
  });
});
