import type { Settings } from "../../../lib/types";

const LOCAL_PROVIDERS = new Set([
  "ollama",
  "lmstudio",
  "localai",
  "vllm",
  "xinference",
  "omlx",
  "apple_intelligence",
]);

/**
 * Determine whether post-processing is enabled but unconfigured
 * (i.e. missing active API keys or missing valid cached text models).
 */
export function isPostProcessUnconfigured(
  settings: Partial<Settings> | null | undefined,
): boolean {
  if (!settings || !settings.post_process_enabled) {
    return false;
  }

  // 1. Text models pool
  const cachedTextModels = (settings.cached_models || []).filter(
    (m) => m.model_type === "text",
  );
  if (cachedTextModels.length === 0) {
    return true;
  }

  // 2. Check model binding
  let selectedModelProviderId: string | undefined;

  if (settings.multi_model_post_process_enabled) {
    const selectedCount = settings.multi_model_selected_ids?.length || 0;
    if (selectedCount === 0) {
      return true;
    }
    const firstSelectedId = settings.multi_model_selected_ids?.[0];
    const foundModel = cachedTextModels.find((m) => m.id === firstSelectedId);
    if (!foundModel) {
      return true;
    }
    selectedModelProviderId = foundModel.provider_id;
  } else {
    const selectedModelId = settings.selected_prompt_model?.primary_id;
    if (!selectedModelId) {
      return true;
    }
    const selectedModel = cachedTextModels.find(
      (m) => m.id === selectedModelId,
    );
    if (!selectedModel) {
      return true;
    }
    selectedModelProviderId = selectedModel.provider_id;
  }

  const activeProviderId =
    settings.post_process_provider_id || selectedModelProviderId || "openai";
  const targetProviderId = selectedModelProviderId || activeProviderId;

  // 3. Local providers do not require cloud API keys
  if (LOCAL_PROVIDERS.has(targetProviderId)) {
    return false;
  }

  // 4. Custom provider validation (base_url and localhost exemption)
  const isCustomTarget =
    targetProviderId === "custom" ||
    targetProviderId.startsWith("custom-") ||
    activeProviderId === "custom";

  if (isCustomTarget) {
    const customProvider =
      settings.post_process_providers?.find((p) => p.id === targetProviderId) ||
      (targetProviderId === "custom" || activeProviderId === "custom"
        ? settings.post_process_providers?.find((p) => p.id === "custom")
        : undefined);

    if (
      !customProvider?.base_url ||
      customProvider.base_url.trim().length === 0
    ) {
      return true;
    }

    // If custom endpoint points to localhost / 127.0.0.1, exempt from API key requirement
    const trimmedUrl = customProvider.base_url.trim().toLowerCase();
    try {
      const parsed = new URL(trimmedUrl);
      if (
        parsed.hostname === "localhost" ||
        parsed.hostname === "127.0.0.1" ||
        parsed.hostname === "::1" ||
        parsed.hostname === "0.0.0.0"
      ) {
        return false;
      }
    } catch {
      if (
        /^(https?:\/\/)?(localhost|127\.0\.0\.1|::1|0\.0\.0\.0)(:\d+)?/i.test(
          trimmedUrl,
        )
      ) {
        return false;
      }
    }
  }

  // 5. Check API keys
  const keys = settings.post_process_api_keys?.[targetProviderId] || [];
  const hasKeyInRecord = Array.isArray(keys)
    ? keys.some(
        (k) =>
          k &&
          k.enabled &&
          typeof k.key === "string" &&
          k.key.trim().length > 0,
      )
    : typeof keys === "string" && (keys as string).trim().length > 0;

  const providerObj = (settings.post_process_providers || []).find(
    (p) => p.id === targetProviderId,
  ) as any;
  const hasDirectApiKey = Boolean(
    providerObj &&
      providerObj.enabled !== false &&
      typeof providerObj.api_key === "string" &&
      providerObj.api_key.trim().length > 0,
  );

  const hasActiveKey = hasKeyInRecord || hasDirectApiKey;
  return !hasActiveKey;
}
