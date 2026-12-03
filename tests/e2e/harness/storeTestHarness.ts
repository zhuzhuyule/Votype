/**
 * SettingsStore Test Harness
 * Handles deterministic store isolation, state reset, and snapshot utilities.
 */

import { tauriMock } from "./tauriMockHarness";
import { useSettingsStore } from "../../../src/stores/settingsStore";
import type { CachedModel, Settings } from "../../../src/lib/types";

export function getSettingsState() {
  return useSettingsStore.getState();
}

export function resetSettingsStore(overrides?: Partial<Settings>) {
  const store = useSettingsStore.getState();
  if (store.reset) {
    store.reset();
  }

  // Baseline default state (pure, isolated from previous state)
  const baselineSettings: Partial<Settings> = {
    post_process_enabled: false,
    post_process_providers: [],
    cached_models: [],
    selected_prompt_model: null,
    length_routing_short_model: null,
    length_routing_long_model: null,
    post_process_intent_model: null,
    length_routing_enabled: false,
    proxy_url: null,
    proxy_global_enabled: false,
    punctuation_enabled: false,
    punctuation_model: "punct-zh-en-ct-transformer-2024-04-12-int8",
    app_review_policies: [],
    ...overrides,
  };

  const nextSettings = {
    ...baselineSettings,
  } as Settings;

  useSettingsStore.setState({
    settings: nextSettings,
  });

  tauriMock.syncSettings(nextSettings);
}

/**
 * Evaluates whether post-processing is considered "unconfigured"
 * Contract for Feature 6:
 * Post processing is unconfigured when enabled, but has:
 * - No text models in cached_models
 * - OR no valid active provider / API key
 */
export function isPostProcessingUnconfigured(
  settings: Partial<Settings> | null | undefined,
): boolean {
  if (!settings?.post_process_enabled) {
    return false;
  }

  const textModels = (settings.cached_models || []).filter(
    (m: CachedModel) => m.model_type === "text",
  );
  if (textModels.length === 0) {
    return true;
  }

  const selectedModelId = settings.selected_prompt_model?.primary_id;
  if (!selectedModelId) {
    return true;
  }

  const selectedModel = textModels.find((m) => m.id === selectedModelId);
  if (!selectedModel) {
    return true;
  }

  // Check provider key if not local
  const provider = (settings.post_process_providers || []).find(
    (p) => p.id === selectedModel.provider_id,
  );

  // If local provider (e.g. ollama, lmstudio, apple_intelligence), api_key is not strictly required
  const localProviders = new Set([
    "ollama",
    "lmstudio",
    "localai",
    "vllm",
    "xinference",
    "omlx",
    "apple_intelligence",
  ]);
  if (localProviders.has(selectedModel.provider_id)) {
    return false;
  }

  // Provider must exist, must NOT be explicitly disabled, and must possess non-empty API key
  if (
    !provider ||
    provider.enabled === false ||
    !provider.api_key ||
    provider.api_key.trim().length === 0
  ) {
    return true;
  }

  return false;
}
