import { useCallback, useEffect, useMemo, useState } from "react";
import { useSettings } from "../../../hooks/useSettings";
import type { PostProcessProvider } from "../../../lib/types";
import type { DropdownOption } from "../../ui/Dropdown";
import type { ModelOption } from "./types";

export type PostProcessProviderState = {
  enabled: boolean;
  providers: PostProcessProvider[];
  providerOptions: DropdownOption[];
  selectedProviderId: string;
  selectedProvider: PostProcessProvider | undefined;
  isCustomProvider: boolean;
  isAppleProvider: boolean;
  baseUrl: string;
  handleBaseUrlChange: (value: string) => Promise<void>;
  isBaseUrlUpdating: boolean;
  apiFormat: "open_ai" | "anthropic" | "acp";
  handleApiFormatChange: (
    value: "open_ai" | "anthropic" | "acp",
  ) => Promise<void>;
  isApiFormatUpdating: boolean;
  apiKey: string;
  apiKeys: Record<string, any>;
  handleApiKeyChange: (value: string) => Promise<void>;
  isApiKeyUpdating: boolean;
  modelsEndpoint: string;
  handleModelsEndpointChange: (value: string) => void;
  model: string;
  handleModelChange: (value: string) => void;
  modelOptions: ModelOption[];
  isModelUpdating: boolean;
  isFetchingModels: boolean;
  handleProviderSelect: (providerId: string) => Promise<void>;
  handleModelSelect: (value: string) => void;
  handleModelCreate: (value: string) => void;
  handleRefreshModels: () => void;
  testConnection: () => Promise<string | null>;
  testInference: (
    modelId: string,
  ) => Promise<{ result?: string; error?: string; hasThinking?: boolean }>;
  testInferenceInline: (
    modelId: string,
    extraParams: Record<string, unknown> | null,
    extraHeaders: Record<string, string> | null,
  ) => Promise<
    | {
        content: string;
        hasThinking: boolean;
        durationMs: number | null;
        totalTokens: number | null;
        error?: undefined;
      }
    | { error: string }
  >;
  verifiedProviderIds: Set<string>;
  activeProviderId: string;
  activateProvider: (providerId: string) => Promise<void>;
  lastInferenceResult: {
    result?: string;
    hasThinking?: boolean;
    error?: string;
  } | null;
  setLastInferenceResult: (
    result: { result?: string; hasThinking?: boolean; error?: string } | null,
  ) => void;
};

const APPLE_PROVIDER_ID = "apple_intelligence";

export const usePostProcessProviderState = (): PostProcessProviderState => {
  const {
    settings,
    isUpdating,
    setPostProcessProvider,
    updatePostProcessBaseUrl,
    updatePostProcessApiKey,
    updatePostProcessModel,
    fetchPostProcessModels,
    postProcessModelOptions,
    updateCustomProvider,
    testPostProcessInference,
  } = useSettings();

  const enabled = settings?.post_process_enabled || false;

  const providers = useMemo(
    () => settings?.post_process_providers ?? [],
    [settings?.post_process_providers],
  );

  // Determine the active provider from settings, ensuring it exists; empty when no providers exist
  const activeProviderId = useMemo(() => {
    if (providers.length === 0) {
      return "";
    }
    const savedId = settings?.post_process_provider_id;
    // Verify the saved provider still exists in the list
    if (savedId && providers.some((p) => p.id === savedId)) {
      return savedId;
    }
    return providers[0]?.id ?? "";
  }, [providers, settings?.post_process_provider_id]);

  // Local state for which provider is currently being viewed/edited
  const [viewingProviderId, setViewingProviderId] =
    useState<string>(activeProviderId);

  // Derive an always-valid viewing provider ID without calling setState during render
  const effectiveViewingProviderId = useMemo(() => {
    if (providers.length === 0) {
      return "";
    }
    if (
      viewingProviderId &&
      providers.some((p) => p.id === viewingProviderId)
    ) {
      return viewingProviderId;
    }
    return activeProviderId;
  }, [providers, viewingProviderId, activeProviderId]);

  // Keep local state in sync when providers are loaded or removed
  useEffect(() => {
    if (viewingProviderId !== effectiveViewingProviderId) {
      setViewingProviderId(effectiveViewingProviderId);
    }
  }, [viewingProviderId, effectiveViewingProviderId]);

  const selectedProvider = useMemo(() => {
    if (providers.length === 0 || !effectiveViewingProviderId) {
      return undefined;
    }
    return providers.find(
      (provider) => provider.id === effectiveViewingProviderId,
    );
  }, [providers, effectiveViewingProviderId]);

  const isAppleProvider = selectedProvider?.id === APPLE_PROVIDER_ID;

  // Use settings directly as single source of truth
  const baseUrl = selectedProvider?.base_url ?? "";
  const apiKeyEntries = effectiveViewingProviderId
    ? (settings?.post_process_api_keys?.[effectiveViewingProviderId] ?? [])
    : [];
  const apiKey =
    (Array.isArray(apiKeyEntries)
      ? apiKeyEntries.find((e: any) => e.enabled && e.key)?.key
      : typeof apiKeyEntries === "string"
        ? apiKeyEntries
        : "") ?? "";
  const model = effectiveViewingProviderId
    ? (settings?.post_process_models?.[effectiveViewingProviderId] ?? "")
    : "";
  const modelsEndpoint = selectedProvider?.models_endpoint ?? "";
  const apiFormat = selectedProvider?.api_format ?? "open_ai";

  const handleApiFormatChange = useCallback(
    async (value: "open_ai" | "anthropic" | "acp") => {
      if (!selectedProvider || value === apiFormat) {
        return;
      }
      await updateCustomProvider({
        providerId: selectedProvider.id,
        apiFormat: value,
      });
    },
    [selectedProvider, apiFormat, updateCustomProvider],
  );

  const providerOptions = useMemo<DropdownOption[]>(() => {
    return providers.map((provider) => ({
      value: provider.id,
      label: provider.label,
    }));
  }, [providers]);

  const handleProviderSelect = useCallback(async (providerId: string) => {
    setViewingProviderId(providerId);
  }, []);

  const handleBaseUrlChange = useCallback(
    async (value: string) => {
      if (!selectedProvider) {
        return;
      }
      const trimmed = value.trim();
      if (trimmed && trimmed !== baseUrl) {
        await updatePostProcessBaseUrl(selectedProvider.id, trimmed);
      }
    },
    [selectedProvider, baseUrl, updatePostProcessBaseUrl],
  );

  const handleApiKeyChange = useCallback(
    async (value: string) => {
      if (!effectiveViewingProviderId) return;
      const trimmed = value.trim();
      if (trimmed !== apiKey) {
        await updatePostProcessApiKey(effectiveViewingProviderId, trimmed);
      }
    },
    [apiKey, effectiveViewingProviderId, updatePostProcessApiKey],
  );

  const handleModelsEndpointChange = useCallback(
    (value: string) => {
      if (!effectiveViewingProviderId) return;
      const trimmed = value.trim();
      if (trimmed !== modelsEndpoint) {
        void updateCustomProvider({
          providerId: effectiveViewingProviderId,
          modelsEndpoint: trimmed,
        });
      }
    },
    [effectiveViewingProviderId, modelsEndpoint, updateCustomProvider],
  );

  const handleModelChange = useCallback(
    (value: string) => {
      if (!effectiveViewingProviderId) return;
      const trimmed = value.trim();
      if (trimmed !== model) {
        void updatePostProcessModel(effectiveViewingProviderId, trimmed);
      }
    },
    [model, effectiveViewingProviderId, updatePostProcessModel],
  );

  const handleModelSelect = useCallback(
    (value: string) => {
      if (!effectiveViewingProviderId) return;
      void updatePostProcessModel(effectiveViewingProviderId, value.trim());
    },
    [effectiveViewingProviderId, updatePostProcessModel],
  );

  const handleModelCreate = useCallback(
    (value: string) => {
      if (!effectiveViewingProviderId) return;
      void updatePostProcessModel(effectiveViewingProviderId, value);
    },
    [effectiveViewingProviderId, updatePostProcessModel],
  );

  const handleRefreshModels = useCallback(() => {
    if (!selectedProvider || !effectiveViewingProviderId || isAppleProvider) {
      return;
    }
    fetchPostProcessModels(effectiveViewingProviderId).catch((error) => {
      console.error("Failed to fetch models:", error);
    });
  }, [
    fetchPostProcessModels,
    isAppleProvider,
    selectedProvider,
    effectiveViewingProviderId,
  ]);

  const [verifiedProviderIds, setVerifiedProviderIds] = useState<Set<string>>(
    new Set(),
  );

  const testConnection = useCallback(async (): Promise<string | null> => {
    if (!selectedProvider || !effectiveViewingProviderId || isAppleProvider) {
      return null;
    }
    try {
      await fetchPostProcessModels(effectiveViewingProviderId);
      setVerifiedProviderIds((prev) => {
        const next = new Set(prev);
        next.add(effectiveViewingProviderId);
        return next;
      });
      return null;
    } catch (error) {
      setVerifiedProviderIds((prev) => {
        const next = new Set(prev);
        next.delete(effectiveViewingProviderId);
        return next;
      });
      return typeof error === "string" ? error : JSON.stringify(error);
    }
  }, [
    fetchPostProcessModels,
    isAppleProvider,
    selectedProvider,
    effectiveViewingProviderId,
  ]);

  const testInference = useCallback(
    async (
      modelId: string,
    ): Promise<{ result?: string; error?: string; hasThinking?: boolean }> => {
      if (!selectedProvider || !effectiveViewingProviderId) {
        return { error: "No provider selected" };
      }
      try {
        const { content, reasoning_content } = await testPostProcessInference(
          effectiveViewingProviderId,
          modelId,
        );

        const hasThinking =
          !!reasoning_content ||
          (!!content &&
            (content.includes("<think>") || content.includes("</think>")));

        const finalResult = content || "No response content";

        return {
          result: finalResult,
          hasThinking,
        };
      } catch (error) {
        return {
          error: typeof error === "string" ? error : JSON.stringify(error),
        };
      }
    },
    [testPostProcessInference, selectedProvider, effectiveViewingProviderId],
  );

  const testInferenceInline = useCallback(
    async (
      modelId: string,
      extraParams: Record<string, unknown> | null,
      extraHeaders: Record<string, string> | null,
    ): Promise<
      | {
          content: string;
          hasThinking: boolean;
          durationMs: number | null;
          totalTokens: number | null;
          error?: undefined;
        }
      | { error: string }
    > => {
      if (!selectedProvider || !effectiveViewingProviderId) {
        return { error: "No provider selected" };
      }
      try {
        const result = await testPostProcessInference(
          effectiveViewingProviderId,
          modelId,
          {
            extraParams,
            extraHeaders,
          },
        );
        const rawContent = result.content ?? "";
        const mainContent = rawContent
          .replace(/<think>[\s\S]*?<\/think>/g, "")
          .trim();
        if (!mainContent) {
          return { error: "Empty response from provider" };
        }
        const hasThinking =
          (typeof result.reasoning_content === "string" &&
            result.reasoning_content.trim().length > 0) ||
          /<think>[\s\S]*?<\/think>/.test(rawContent);
        return {
          content: mainContent,
          hasThinking,
          durationMs: result.duration_ms ?? null,
          totalTokens: result.total_tokens ?? null,
        };
      } catch (e) {
        return { error: typeof e === "string" ? e : JSON.stringify(e) };
      }
    },
    [testPostProcessInference, selectedProvider, effectiveViewingProviderId],
  );

  const [lastInferenceResult, setLastInferenceResult] = useState<{
    result?: string;
    hasThinking?: boolean;
    error?: string;
  } | null>(null);

  const availableModelsRaw = effectiveViewingProviderId
    ? postProcessModelOptions[effectiveViewingProviderId] || []
    : [];
  const modelOptions = useMemo<ModelOption[]>(() => {
    const seen = new Set<string>();
    const options: ModelOption[] = [];

    const upsert = (
      value: string | null | undefined,
      label?: string | null,
    ) => {
      const trimmed = value?.trim();
      if (!trimmed || seen.has(trimmed)) return;
      seen.add(trimmed);
      const friendly = label?.trim();
      options.push({
        value: trimmed,
        label: friendly && friendly !== trimmed ? friendly : trimmed,
      });
    };

    // Add available models from API — use backend-supplied display_name
    // when the provider exposes one (e.g. Anthropic `display_name`), so
    // dropdowns show "Claude Opus 4.1" instead of bare "claude-opus-4-1".
    for (const candidate of availableModelsRaw) {
      upsert(candidate.id, candidate.display_name);
    }

    // Ensure current model is in the list
    upsert(model);

    return options;
  }, [availableModelsRaw, model]);

  const isBaseUrlUpdating = effectiveViewingProviderId
    ? isUpdating(`post_process_base_url:${effectiveViewingProviderId}`)
    : false;
  const isApiKeyUpdating = effectiveViewingProviderId
    ? isUpdating(`post_process_api_key:${effectiveViewingProviderId}`)
    : false;
  const isModelUpdating = effectiveViewingProviderId
    ? isUpdating(`post_process_model:${effectiveViewingProviderId}`)
    : false;
  const isApiFormatUpdating = effectiveViewingProviderId
    ? isUpdating(`update_custom_provider:${effectiveViewingProviderId}`)
    : false;
  const isFetchingModels = effectiveViewingProviderId
    ? isUpdating(`post_process_models_fetch:${effectiveViewingProviderId}`)
    : false;

  const isCustomProvider = selectedProvider?.id === "custom";

  // No automatic fetching - user must click refresh button

  // All API keys for checking empty providers
  const apiKeys = settings?.post_process_api_keys ?? {};

  return {
    enabled,
    providers,
    providerOptions,
    selectedProviderId: effectiveViewingProviderId, // Keep for compatibility or rename
    activeProviderId,
    selectedProvider,
    isCustomProvider,
    isAppleProvider,
    baseUrl,
    handleBaseUrlChange,
    isBaseUrlUpdating,
    apiFormat,
    handleApiFormatChange,
    isApiFormatUpdating,
    apiKey,
    apiKeys,
    handleApiKeyChange,
    isApiKeyUpdating,
    model,
    handleModelChange,
    modelOptions,
    isModelUpdating,
    isFetchingModels,
    handleProviderSelect,
    handleModelSelect,
    handleModelCreate,
    handleRefreshModels,
    modelsEndpoint,
    handleModelsEndpointChange,
    testConnection,
    testInference,
    testInferenceInline,
    verifiedProviderIds,
    activateProvider: setPostProcessProvider,
    lastInferenceResult,
    setLastInferenceResult,
  };
};
