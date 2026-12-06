import {
  Badge,
  Box,
  Button,
  Flex,
  Grid,
  IconButton,
  Select,
  Text,
  TextField,
  Tooltip,
} from "@radix-ui/themes";
import {
  IconAlertTriangle,
  IconCheck,
  IconDownload,
  IconEye,
  IconEyeOff,
  IconLoader2,
  IconPlayerPlay,
  IconRoute,
  IconTrash,
  IconWand,
} from "@tabler/icons-react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import React, {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import type {
  SemanticClassifyResult,
  SemanticRouterBackend,
  SemanticRouterConfig,
  SemanticScoreItem,
} from "../../../bindings";
import { useSettings } from "../../../hooks/useSettings";
import type { PostProcessProvider } from "../../../lib/types";
import { Card } from "../../ui/Card";
import { ModelChainSelector } from "../../ui/ModelChainSelector";
import { TooltipIcon } from "../../ui/TooltipIcon";
import { isAcpProviderObject, isAppleProviderObject } from "./ApiSettings";

const INLINE_CHAIN_WRAPPER_CLASS =
  "[&>.rt-Flex]:flex-row! [&>.rt-Flex]:items-center! [&>.rt-Flex]:gap-1.5!";

interface LocalSemanticModelStatus {
  id: string;
  name: string;
  size_mb: number;
  role: string;
  downloaded: boolean;
  downloading: boolean;
}

interface LocalSemanticDownloadProgress {
  model_id: string;
  progress: number;
  downloaded_bytes: number;
  total_bytes: number;
}

type NormalizedSemanticRouterConfig = {
  backend: SemanticRouterBackend;
  endpoint_url: string;
  api_key: string;
  model_id: string;
  embeddings_endpoint_url: string;
  embeddings_api_key: string;
  classify_endpoint_url: string;
  classify_api_key: string;
  min_confidence: number;
  min_margin: number;
  timeout_ms: number;
};

const ALL_ACTION_LABELS = [
  "pass_through",
  "lite_polish",
  "full_polish",
] as const;

const DEFAULT_CONFIG: NormalizedSemanticRouterConfig = {
  backend: "off",
  endpoint_url: "",
  api_key: "",
  model_id: "",
  embeddings_endpoint_url: "",
  embeddings_api_key: "",
  classify_endpoint_url: "",
  classify_api_key: "",
  min_confidence: 0.55,
  min_margin: 0.08,
  timeout_ms: 3500,
};

function getSlotCredentials(
  cfg: NormalizedSemanticRouterConfig,
  mode: SemanticRouterBackend,
): { url: string; key: string } {
  if (mode === "open_ai_embeddings") {
    return {
      url:
        cfg.embeddings_endpoint_url ||
        (cfg.backend === "open_ai_embeddings" ? cfg.endpoint_url : ""),
      key:
        cfg.embeddings_api_key ||
        (cfg.backend === "open_ai_embeddings" ? cfg.api_key : ""),
    };
  }
  if (mode === "classify_http") {
    return {
      url:
        cfg.classify_endpoint_url ||
        (cfg.backend === "classify_http" ? cfg.endpoint_url : ""),
      key:
        cfg.classify_api_key ||
        (cfg.backend === "classify_http" ? cfg.api_key : ""),
    };
  }
  return { url: "", key: "" };
}

function normalizeConfig(
  raw?: SemanticRouterConfig | null,
): NormalizedSemanticRouterConfig {
  const backend = raw?.backend ?? DEFAULT_CONFIG.backend;
  const legacyUrl = raw?.endpoint_url ?? DEFAULT_CONFIG.endpoint_url;
  const legacyKey = raw?.api_key ?? DEFAULT_CONFIG.api_key;
  return {
    backend,
    endpoint_url: legacyUrl,
    api_key: legacyKey,
    model_id: raw?.model_id ?? DEFAULT_CONFIG.model_id,
    embeddings_endpoint_url:
      raw?.embeddings_endpoint_url ||
      (backend === "open_ai_embeddings" ? legacyUrl : ""),
    embeddings_api_key:
      raw?.embeddings_api_key ||
      (backend === "open_ai_embeddings" ? legacyKey : ""),
    classify_endpoint_url:
      raw?.classify_endpoint_url ||
      (backend === "classify_http" ? legacyUrl : ""),
    classify_api_key:
      raw?.classify_api_key || (backend === "classify_http" ? legacyKey : ""),
    min_confidence:
      typeof raw?.min_confidence === "number" &&
      Number.isFinite(raw.min_confidence)
        ? raw.min_confidence
        : DEFAULT_CONFIG.min_confidence,
    min_margin:
      typeof raw?.min_margin === "number" && Number.isFinite(raw.min_margin)
        ? raw.min_margin
        : DEFAULT_CONFIG.min_margin,
    timeout_ms:
      typeof raw?.timeout_ms === "number" && Number.isFinite(raw.timeout_ms)
        ? raw.timeout_ms
        : DEFAULT_CONFIG.timeout_ms,
  };
}

function clampNumber(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

function roundToTwoDecimals(value: number): number {
  return Math.round(value * 100) / 100;
}

function parseClampedFloat(
  raw: string,
  fallback: number,
  min: number,
  max: number,
): number {
  const parsed = Number.parseFloat(raw);
  if (!Number.isFinite(parsed)) return fallback;
  return roundToTwoDecimals(clampNumber(parsed, min, max));
}

function parseClampedInt(
  raw: string,
  fallback: number,
  min: number,
  max: number,
): number {
  const parsed = Number.parseInt(raw, 10);
  if (!Number.isFinite(parsed)) return fallback;
  return Math.round(clampNumber(parsed, min, max));
}

function buildProviderEndpointUrl(
  baseUrl: string,
  backend: SemanticRouterBackend,
): string {
  const trimmed = baseUrl.trim().replace(/\/+$/, "");
  if (!trimmed) return "";
  if (backend === "open_ai_embeddings") {
    return trimmed.endsWith("/embeddings") ? trimmed : `${trimmed}/embeddings`;
  }
  return trimmed;
}

function configsEqual(
  a: NormalizedSemanticRouterConfig,
  b: NormalizedSemanticRouterConfig,
): boolean {
  return (
    a.backend === b.backend &&
    a.model_id === b.model_id &&
    a.embeddings_endpoint_url === b.embeddings_endpoint_url &&
    a.embeddings_api_key === b.embeddings_api_key &&
    a.classify_endpoint_url === b.classify_endpoint_url &&
    a.classify_api_key === b.classify_api_key &&
    a.min_confidence === b.min_confidence &&
    a.min_margin === b.min_margin &&
    a.timeout_ms === b.timeout_ms
  );
}

interface SemanticRouterSectionProps {
  smartRoutingEnabled?: boolean;
  standalone?: boolean;
}

export const SemanticRouterSection: React.FC<SemanticRouterSectionProps> = ({
  smartRoutingEnabled = true,
  standalone = false,
}) => {
  const { t } = useTranslation();
  const { settings, updateSetting, updateModelChain, isUpdating } =
    useSettings();

  const persisted = useMemo(
    () => normalizeConfig(settings?.semantic_router),
    [settings?.semantic_router],
  );

  const [backend, setBackend] = useState<SemanticRouterBackend>(
    persisted.backend,
  );
  const initialSlot = getSlotCredentials(persisted, persisted.backend);
  const [endpointUrl, setEndpointUrl] = useState(initialSlot.url);
  const [apiKey, setApiKey] = useState(initialSlot.key);
  const [modelId, setModelId] = useState(persisted.model_id);
  const [minConfidenceText, setMinConfidenceText] = useState(
    String(persisted.min_confidence),
  );
  const [minMarginText, setMinMarginText] = useState(
    String(persisted.min_margin),
  );
  const [timeoutMsText, setTimeoutMsText] = useState(
    String(persisted.timeout_ms),
  );
  const [showApiKey, setShowApiKey] = useState(false);
  const [justSaved, setJustSaved] = useState(false);

  const [testText, setTestText] = useState(() =>
    t(
      "settings.postProcessing.semanticRouter.testDefaultText",
      "Um, I think today's proposal looks pretty good",
    ),
  );
  const [isTesting, setIsTesting] = useState(false);
  const [testError, setTestError] = useState<string | null>(null);
  const [testResult, setTestResult] = useState<SemanticClassifyResult | null>(
    null,
  );

  const [localModels, setLocalModels] = useState<LocalSemanticModelStatus[]>(
    [],
  );
  const [localDownloadProgress, setLocalDownloadProgress] = useState<
    Record<string, number>
  >({});

  const refreshLocalModels = useCallback(async () => {
    try {
      const list = await invoke<LocalSemanticModelStatus[]>(
        "get_local_semantic_models_status",
      );
      setLocalModels(list);
    } catch (err) {
      console.error("Failed to fetch local semantic models status:", err);
    }
  }, []);

  useEffect(() => {
    if (backend === "local_onnx") {
      void refreshLocalModels();
    }
  }, [backend, refreshLocalModels]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void listen<LocalSemanticDownloadProgress>(
      "semantic-model-download-progress",
      (event) => {
        const { model_id, progress } = event.payload;
        setLocalDownloadProgress((prev) => ({ ...prev, [model_id]: progress }));
      },
    ).then((fn) => {
      unlisten = fn;
    });
    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  const handleDownloadLocalModel = useCallback(
    async (targetModelId: string) => {
      setLocalModels((prev) =>
        prev.map((m) =>
          m.id === targetModelId ? { ...m, downloading: true } : m,
        ),
      );
      setLocalDownloadProgress((prev) => ({ ...prev, [targetModelId]: 0 }));
      try {
        await invoke("download_local_semantic_model", {
          modelId: targetModelId,
        });
        toast.success(
          t(
            "settings.postProcessing.semanticRouter.localDownloadSuccess",
            "Downloaded {{model}}",
            { model: targetModelId },
          ),
        );
      } catch (err) {
        toast.error(
          t(
            "settings.postProcessing.semanticRouter.localDownloadFailed",
            "Download failed: {{error}}",
            { error: typeof err === "string" ? err : String(err) },
          ),
        );
      } finally {
        setLocalDownloadProgress((prev) => {
          const next = { ...prev };
          delete next[targetModelId];
          return next;
        });
        await refreshLocalModels();
      }
    },
    [refreshLocalModels, t],
  );

  const handleDeleteLocalModel = useCallback(
    async (targetModelId: string) => {
      try {
        await invoke("delete_local_semantic_model", { modelId: targetModelId });
        toast.success(
          t(
            "settings.postProcessing.semanticRouter.localDeleteSuccess",
            "Deleted {{model}}",
            { model: targetModelId },
          ),
        );
        await refreshLocalModels();
      } catch (err) {
        toast.error(
          t(
            "settings.postProcessing.semanticRouter.localDeleteFailed",
            "Delete failed: {{error}}",
            { error: typeof err === "string" ? err : String(err) },
          ),
        );
      }
    },
    [refreshLocalModels, t],
  );

  const savedTimerRef = useRef<number | null>(null);

  useEffect(() => {
    setBackend(persisted.backend);
    const slot = getSlotCredentials(persisted, persisted.backend);
    setEndpointUrl(slot.url);
    setApiKey(slot.key);
    setModelId(persisted.model_id);
    setMinConfidenceText(String(persisted.min_confidence));
    setMinMarginText(String(persisted.min_margin));
    setTimeoutMsText(String(persisted.timeout_ms));
  }, [persisted]);

  useEffect(() => {
    return () => {
      if (savedTimerRef.current !== null) {
        window.clearTimeout(savedTimerRef.current);
      }
    };
  }, []);

  const buildSanitizedConfig = useCallback(
    (
      overrides?: Partial<NormalizedSemanticRouterConfig>,
    ): NormalizedSemanticRouterConfig => {
      const nextBackend = overrides?.backend ?? backend;
      const activeUrl = (overrides?.endpoint_url ?? endpointUrl).trim();
      const activeKey = (overrides?.api_key ?? apiKey).trim();
      const nextModelId = (overrides?.model_id ?? modelId).trim();
      const nextMinConfidence =
        overrides?.min_confidence ??
        parseClampedFloat(
          minConfidenceText,
          DEFAULT_CONFIG.min_confidence,
          0.3,
          0.95,
        );
      const nextMinMargin =
        overrides?.min_margin ??
        parseClampedFloat(minMarginText, DEFAULT_CONFIG.min_margin, 0.01, 0.5);
      const nextTimeoutMs =
        overrides?.timeout_ms ??
        parseClampedInt(timeoutMsText, DEFAULT_CONFIG.timeout_ms, 300, 10000);

      // Preserve per-mode slots independently; only update the slot currently being edited
      let nextEmbeddingsUrl =
        overrides?.embeddings_endpoint_url ?? persisted.embeddings_endpoint_url;
      let nextEmbeddingsKey =
        overrides?.embeddings_api_key ?? persisted.embeddings_api_key;
      let nextClassifyUrl =
        overrides?.classify_endpoint_url ?? persisted.classify_endpoint_url;
      let nextClassifyKey =
        overrides?.classify_api_key ?? persisted.classify_api_key;

      const isSwitchingMode =
        overrides?.backend !== undefined && overrides.backend !== backend;

      if (!isSwitchingMode) {
        if (backend === "open_ai_embeddings") {
          nextEmbeddingsUrl = activeUrl;
          nextEmbeddingsKey = activeKey;
        } else if (backend === "classify_http") {
          nextClassifyUrl = activeUrl;
          nextClassifyKey = activeKey;
        }
      } else {
        // Persist current mode's edits before switching to nextBackend
        if (backend === "open_ai_embeddings") {
          nextEmbeddingsUrl = endpointUrl.trim();
          nextEmbeddingsKey = apiKey.trim();
        } else if (backend === "classify_http") {
          nextClassifyUrl = endpointUrl.trim();
          nextClassifyKey = apiKey.trim();
        }
      }

      const resolvedActiveUrl =
        nextBackend === "open_ai_embeddings"
          ? nextEmbeddingsUrl
          : nextBackend === "classify_http"
            ? nextClassifyUrl
            : persisted.endpoint_url;
      const resolvedActiveKey =
        nextBackend === "open_ai_embeddings"
          ? nextEmbeddingsKey
          : nextBackend === "classify_http"
            ? nextClassifyKey
            : persisted.api_key;

      return {
        backend: nextBackend,
        endpoint_url: resolvedActiveUrl,
        api_key: resolvedActiveKey,
        model_id: nextModelId,
        embeddings_endpoint_url: nextEmbeddingsUrl,
        embeddings_api_key: nextEmbeddingsKey,
        classify_endpoint_url: nextClassifyUrl,
        classify_api_key: nextClassifyKey,
        min_confidence: nextMinConfidence,
        min_margin: nextMinMargin,
        timeout_ms: nextTimeoutMs,
      };
    },
    [
      apiKey,
      backend,
      endpointUrl,
      minConfidenceText,
      minMarginText,
      modelId,
      persisted,
      timeoutMsText,
    ],
  );

  const draftConfig = useMemo(
    () => buildSanitizedConfig(),
    [buildSanitizedConfig],
  );
  const isDirty = useMemo(
    () => !configsEqual(draftConfig, persisted),
    [draftConfig, persisted],
  );

  const persistConfig = useCallback(
    async (
      nextConfig: NormalizedSemanticRouterConfig,
      options?: { silent?: boolean },
    ) => {
      const slot = getSlotCredentials(nextConfig, nextConfig.backend);
      setEndpointUrl(slot.url);
      setApiKey(slot.key);
      setModelId(nextConfig.model_id);
      setMinConfidenceText(String(nextConfig.min_confidence));
      setMinMarginText(String(nextConfig.min_margin));
      setTimeoutMsText(String(nextConfig.timeout_ms));

      try {
        await updateSetting("semantic_router", nextConfig);
        if (!options?.silent) {
          setJustSaved(true);
          if (savedTimerRef.current !== null) {
            window.clearTimeout(savedTimerRef.current);
          }
          savedTimerRef.current = window.setTimeout(() => {
            setJustSaved(false);
          }, 1800);
        }
      } catch (err) {
        console.error("Failed to save semantic router config:", err);
        toast.error(
          t(
            "settings.postProcessing.semanticRouter.saveFailed",
            "Failed to save semantic router config",
          ),
        );
      }
    },
    [t, updateSetting],
  );

  const handleBackendChange = useCallback(
    async (nextValue: string) => {
      const nextBackend = nextValue as SemanticRouterBackend;
      setBackend(nextBackend);
      setTestError(null);
      setTestResult(null);
      const nextConfig = buildSanitizedConfig({ backend: nextBackend });
      await persistConfig(nextConfig);
    },
    [buildSanitizedConfig, persistConfig],
  );

  const handleBlurAutoSave = useCallback(() => {
    const nextConfig = buildSanitizedConfig();
    if (!configsEqual(nextConfig, persisted)) {
      void persistConfig(nextConfig);
    }
  }, [buildSanitizedConfig, persistConfig, persisted]);

  const handleManualSave = useCallback(() => {
    const nextConfig = buildSanitizedConfig();
    void persistConfig(nextConfig);
  }, [buildSanitizedConfig, persistConfig]);

  const cloudProviders = useMemo<PostProcessProvider[]>(() => {
    return (settings?.post_process_providers ?? []).filter(
      (provider) =>
        !isAcpProviderObject(provider) &&
        !isAppleProviderObject(provider) &&
        Boolean(provider.base_url?.trim()),
    );
  }, [settings?.post_process_providers]);

  const handleFillFromProvider = useCallback(
    async (provider: PostProcessProvider) => {
      const nextUrl = buildProviderEndpointUrl(provider.base_url, backend);
      const keyEntries = settings?.post_process_api_keys?.[provider.id] ?? [];
      const activeKey =
        keyEntries
          .find((entry) => entry.enabled !== false && entry.key.trim())
          ?.key.trim() ??
        keyEntries.find((entry) => entry.key.trim())?.key.trim() ??
        "";

      const nextConfig = buildSanitizedConfig({
        endpoint_url: nextUrl,
        api_key: activeKey,
      });
      setEndpointUrl(nextUrl);
      setApiKey(activeKey);
      await persistConfig(nextConfig);
      toast.success(
        t(
          "settings.postProcessing.semanticRouter.providerFilled",
          "Filled endpoint and API key from {{provider}}",
          { provider: provider.label },
        ),
      );
    },
    [
      backend,
      buildSanitizedConfig,
      persistConfig,
      settings?.post_process_api_keys,
      t,
    ],
  );

  const samplePrompts = useMemo(
    () => [
      {
        key: "pass_through",
        text: t(
          "settings.postProcessing.semanticRouter.samplePassThrough",
          "Got it, thanks",
        ),
      },
      {
        key: "lite_polish",
        text: t(
          "settings.postProcessing.semanticRouter.sampleLitePolish",
          "Um, let's talk tomorrow",
        ),
      },
      {
        key: "full_polish",
        text: t(
          "settings.postProcessing.semanticRouter.sampleFullPolish",
          "Merge the PR into main and debug the async race condition",
        ),
      },
    ],
    [t],
  );

  const handleRunTest = useCallback(async () => {
    const trimmedText = testText.trim();
    if (!trimmedText || isTesting) return;

    const currentConfig = buildSanitizedConfig();
    setIsTesting(true);
    setTestError(null);

    try {
      const result = await invoke<SemanticClassifyResult>(
        "test_semantic_router_classify",
        {
          text: trimmedText,
          config: currentConfig,
        },
      );
      setTestResult(result);
    } catch (err) {
      setTestResult(null);
      setTestError(typeof err === "string" ? err : String(err));
    } finally {
      setIsTesting(false);
    }
  }, [buildSanitizedConfig, isTesting, testText]);

  const getActionLabel = useCallback(
    (label: string) => {
      switch (label) {
        case "pass_through":
          return t(
            "settings.postProcessing.semanticRouter.actionPassThrough",
            "Pass Through",
          );
        case "lite_polish":
          return t(
            "settings.postProcessing.semanticRouter.actionLitePolish",
            "Lite Polish",
          );
        case "full_polish":
          return t(
            "settings.postProcessing.semanticRouter.actionFullPolish",
            "Full Polish",
          );
        default:
          return label;
      }
    },
    [t],
  );

  const getFallbackReasonLabel = useCallback(
    (reason: string | null) => {
      if (!reason) return null;
      switch (reason) {
        case "low_confidence":
          return t(
            "settings.postProcessing.semanticRouter.reasonLowConfidence",
            "Low confidence",
          );
        case "low_margin":
          return t(
            "settings.postProcessing.semanticRouter.reasonLowMargin",
            "Margin too small",
          );
        case "filler_word_guard":
          return t(
            "settings.postProcessing.semanticRouter.reasonFillerWordGuard",
            "Filler word guard",
          );
        default:
          return reason;
      }
    },
    [t],
  );

  const normalizedScores = useMemo<SemanticScoreItem[]>(() => {
    if (!testResult) return [];
    const byLabel = new Map<string, SemanticScoreItem>();
    for (const item of testResult.scores ?? []) {
      byLabel.set(item.label, item);
    }
    for (const label of ALL_ACTION_LABELS) {
      if (!byLabel.has(label)) {
        byLabel.set(label, { label, probability: 0, raw_score: 0 });
      }
    }
    return Array.from(byLabel.values()).sort(
      (a, b) => b.probability - a.probability,
    );
  }, [testResult]);

  const getBarColorClass = (
    label: string,
    topLabel: string,
    decided: boolean,
  ): string => {
    if (label !== topLabel) return "bg-(--gray-7)";
    if (!decided) return "bg-(--amber-9)";
    switch (label) {
      case "pass_through":
        return "bg-(--green-9)";
      case "lite_polish":
        return "bg-(--blue-9)";
      default:
        return "bg-(--violet-9)";
    }
  };

  const expertMode = settings?.expert_mode ?? false;
  const showClassifyOption = expertMode || backend === "classify_http";
  const isLocalOnnx = backend === "local_onnx";
  const isRemoteHttp =
    backend === "open_ai_embeddings" || backend === "classify_http";
  const isConfigurable = isLocalOnnx || isRemoteHttp;
  const hasAnyLocalModel = localModels.some((m) => m.downloaded);
  const isSaving = isUpdating("semantic_router");

  const content = (
    <Flex direction="column" gap={standalone ? "4" : "3"}>
      {/* Header Row */}
      <Flex align="center" justify="between" gap="3" wrap="wrap">
        <Flex align="center" gap="2" className="min-w-0">
          <IconRoute size={15} className="text-(--blue-10) shrink-0" />
          <Text size="2" weight="medium">
            {t(
              "settings.postProcessing.semanticRouter.title",
              "Semantic Fast Routing (Beta)",
            )}
          </Text>
          <TooltipIcon
            text={t(
              "settings.postProcessing.semanticRouter.title",
              "Semantic Fast Routing (Beta)",
            )}
            description={t(
              "settings.postProcessing.semanticRouter.hint",
              "Millisecond-level probability pre-classification. High-confidence matches route directly and skip the LLM; low-confidence or timeouts fall back seamlessly to the intent LLM.",
            )}
          />
        </Flex>

        <Select.Root
          size="1"
          value={backend}
          onValueChange={(value) => void handleBackendChange(value)}
          disabled={isSaving}
        >
          <Select.Trigger
            placeholder={t(
              "settings.postProcessing.semanticRouter.backendPlaceholder",
              "Select routing backend",
            )}
            className="min-w-[230px] cursor-pointer"
          />
          <Select.Content position="popper">
            <Select.Item value="local_onnx">
              {t(
                "settings.postProcessing.semanticRouter.backendLocalOnnx",
                "Local BGE Model (Zero-Latency · Recommended)",
              )}
            </Select.Item>
            <Select.Item value="open_ai_embeddings">
              {t(
                "settings.postProcessing.semanticRouter.backendOpenAiEmbeddings",
                "OpenAI Embeddings Compatible",
              )}
            </Select.Item>
            {showClassifyOption && (
              <Select.Item value="classify_http">
                {t(
                  "settings.postProcessing.semanticRouter.backendClassifyHttp",
                  "Custom /classify Endpoint",
                )}
              </Select.Item>
            )}
            <Select.Item value="off">
              {t(
                "settings.postProcessing.semanticRouter.backendOff",
                "LLM Intent Model (Classic)",
              )}
            </Select.Item>
          </Select.Content>
        </Select.Root>
      </Flex>

      {isConfigurable && !smartRoutingEnabled && (
        <Flex
          align="center"
          gap="2"
          className="rounded-md bg-(--amber-a2) border border-(--amber-a5) px-2.5 py-1.5"
        >
          <IconAlertTriangle size={14} className="text-(--amber-11) shrink-0" />
          <Text size="1" color="amber">
            {t(
              "settings.postProcessing.semanticRouter.smartRoutingRequiredHint",
              "Enable Smart Routing above for semantic fast routing to run during dictation (the live test below works anytime).",
            )}
          </Text>
        </Flex>
      )}

      {/* LLM Intent Model Only Mode */}
      {!isConfigurable && (
        <Flex
          align="center"
          justify="between"
          gap="2"
          pt="2"
          className="border-t border-(--gray-a4)"
        >
          <Flex align="center" gap="1">
            <Text size="2" weight="medium">
              {t("settings.postProcessing.intentModel.title", "Intent model")}
            </Text>
            <TooltipIcon
              text={t(
                "settings.postProcessing.intentModel.title",
                "Intent model",
              )}
              description={t(
                "settings.postProcessing.intentModel.hint",
                "Used for Skill routing (detecting which Skill to use) and smart routing action classification (pass_through / lite_polish / full_polish).",
              )}
            />
          </Flex>
          <Box className={INLINE_CHAIN_WRAPPER_CLASS}>
            <ModelChainSelector
              chain={settings?.post_process_intent_model ?? null}
              onChange={(chain) =>
                void updateModelChain("post_process_intent_model", chain)
              }
              modelFilter={(m) => m.model_type === "text"}
              defaultStrategy="serial"
            />
          </Box>
        </Flex>
      )}

      {/* Configuration Area */}
      {isConfigurable && (
        <Flex direction="column" gap="3">
          {/* Local BGE ONNX Model Manager (Zero Network Config) */}
          {isLocalOnnx && (
            <Flex direction="column" gap="2">
              <Text size="1" color="gray">
                {t(
                  "settings.postProcessing.semanticRouter.localBgeSummary",
                  "Runs locally via ONNX (~20ms) with zero network latency. Download BGE Small to start immediately; optionally add BGE Base for high-precision local cascade.",
                )}
              </Text>
              {localModels.map((model) => {
                const pct = localDownloadProgress[model.id];
                const isPrimary = model.role === "primary";
                return (
                  <Flex
                    key={model.id}
                    align="center"
                    justify="between"
                    gap="2"
                    className="rounded-md border border-(--gray-a4) bg-(--color-panel-solid) px-3 py-2"
                  >
                    <Flex align="center" gap="2" className="min-w-0">
                      <Text size="2" weight="medium" className="truncate">
                        {model.name}
                      </Text>
                      <Badge
                        size="1"
                        variant="soft"
                        color={isPrimary ? "blue" : "gray"}
                      >
                        {isPrimary
                          ? t(
                              "settings.postProcessing.semanticRouter.localRolePrimary",
                              "Primary · Recommended",
                            )
                          : t(
                              "settings.postProcessing.semanticRouter.localRoleCascade",
                              "Optional Cascade",
                            )}
                      </Badge>
                      <Text
                        size="1"
                        color="gray"
                        className="tabular-nums shrink-0"
                      >
                        {model.size_mb} MB
                      </Text>
                    </Flex>

                    <Flex align="center" gap="2" className="shrink-0">
                      {model.downloading ? (
                        <Flex align="center" gap="1">
                          <IconLoader2
                            size={14}
                            className="animate-spin text-(--blue-10)"
                          />
                          <Text
                            size="1"
                            color="blue"
                            className="tabular-nums font-mono"
                          >
                            {typeof pct === "number"
                              ? `${pct.toFixed(0)}%`
                              : t(
                                  "settings.postProcessing.semanticRouter.localDownloading",
                                  "Downloading…",
                                )}
                          </Text>
                        </Flex>
                      ) : model.downloaded ? (
                        <>
                          <Badge size="1" color="green" variant="soft">
                            <IconCheck size={12} />
                            {t(
                              "settings.postProcessing.semanticRouter.localReady",
                              "Ready",
                            )}
                          </Badge>
                          <IconButton
                            size="1"
                            variant="ghost"
                            color="red"
                            aria-label={t(
                              "settings.postProcessing.semanticRouter.localDelete",
                              "Delete model",
                            )}
                            onClick={() =>
                              void handleDeleteLocalModel(model.id)
                            }
                            className="cursor-pointer"
                          >
                            <IconTrash size={14} />
                          </IconButton>
                        </>
                      ) : (
                        <Button
                          size="1"
                          variant={isPrimary ? "solid" : "soft"}
                          onClick={() =>
                            void handleDownloadLocalModel(model.id)
                          }
                          className="cursor-pointer"
                        >
                          <IconDownload size={13} />
                          {t(
                            "settings.postProcessing.semanticRouter.localDownloadBtn",
                            "Download",
                          )}
                        </Button>
                      )}
                    </Flex>
                  </Flex>
                );
              })}
            </Flex>
          )}

          {/* Remote HTTP / Embeddings Configuration */}
          {isRemoteHttp && (
            <>
              {/* Quick-fill from existing cloud providers */}
              {cloudProviders.length > 0 && (
                <Flex align="center" gap="2" wrap="wrap">
                  <Flex align="center" gap="1" className="shrink-0">
                    <IconWand size={13} className="text-(--gray-10)" />
                    <Text size="1" color="gray" weight="medium">
                      {t(
                        "settings.postProcessing.semanticRouter.fillFromProvider",
                        "Fill from existing provider",
                      )}
                    </Text>
                  </Flex>
                  {cloudProviders.map((provider) => (
                    <button
                      key={provider.id}
                      type="button"
                      onClick={() => void handleFillFromProvider(provider)}
                      className="rounded-full border border-(--gray-a5) bg-(--color-panel-solid) px-2.5 py-0.5 text-xs text-(--gray-11) hover:border-(--accent-7) hover:text-(--accent-11) transition-colors cursor-pointer"
                    >
                      {provider.label}
                    </button>
                  ))}
                </Flex>
              )}

              {/* Endpoint / Model / API Key 2-column grid */}
              <Grid columns={{ initial: "1", sm: "2" }} gap="3">
                <Flex
                  direction="column"
                  gap="1"
                  className={
                    backend === "open_ai_embeddings"
                      ? "sm:col-span-2"
                      : undefined
                  }
                >
                  <Text size="1" weight="medium" color="gray">
                    {t(
                      "settings.postProcessing.semanticRouter.endpointUrl",
                      "Endpoint URL",
                    )}
                  </Text>
                  <TextField.Root
                    size="2"
                    value={endpointUrl}
                    onChange={(e) => setEndpointUrl(e.target.value)}
                    onBlur={handleBlurAutoSave}
                    placeholder={
                      backend === "open_ai_embeddings"
                        ? t(
                            "settings.postProcessing.semanticRouter.endpointPlaceholderEmbeddings",
                            "https://api.example.com/v1/embeddings",
                          )
                        : t(
                            "settings.postProcessing.semanticRouter.endpointPlaceholderClassify",
                            "http://100.64.x.x:13267/v1/voice/v1/classify",
                          )
                    }
                  />
                </Flex>

                {backend === "open_ai_embeddings" && (
                  <Flex direction="column" gap="1">
                    <Text size="1" weight="medium" color="gray">
                      {t(
                        "settings.postProcessing.semanticRouter.modelId",
                        "Embedding Model ID",
                      )}
                    </Text>
                    <TextField.Root
                      size="2"
                      value={modelId}
                      onChange={(e) => setModelId(e.target.value)}
                      onBlur={handleBlurAutoSave}
                      placeholder={t(
                        "settings.postProcessing.semanticRouter.modelIdPlaceholder",
                        "text-embedding-3-small / bge-m3",
                      )}
                    />
                  </Flex>
                )}

                <Flex direction="column" gap="1">
                  <Text size="1" weight="medium" color="gray">
                    {t(
                      "settings.postProcessing.semanticRouter.apiKey",
                      "API Key (optional)",
                    )}
                  </Text>
                  <TextField.Root
                    size="2"
                    type={showApiKey ? "text" : "password"}
                    value={apiKey}
                    onChange={(e) => setApiKey(e.target.value)}
                    onBlur={handleBlurAutoSave}
                    placeholder={t(
                      "settings.postProcessing.semanticRouter.apiKeyPlaceholder",
                      "Leave empty for unauthenticated endpoints",
                    )}
                  >
                    <TextField.Slot side="right">
                      <IconButton
                        type="button"
                        size="1"
                        variant="ghost"
                        color="gray"
                        onClick={() => setShowApiKey((prev) => !prev)}
                        aria-label={t(
                          "settings.postProcessing.semanticRouter.toggleApiKeyVisibility",
                          "Toggle API key visibility",
                        )}
                        className="cursor-pointer"
                      >
                        {showApiKey ? (
                          <IconEyeOff size={14} />
                        ) : (
                          <IconEye size={14} />
                        )}
                      </IconButton>
                    </TextField.Slot>
                  </TextField.Root>
                </Flex>
              </Grid>

              {/* Thresholds & Timeout 3-column compact row */}
              <Grid columns={{ initial: "1", sm: "3" }} gap="3" align="end">
                <Flex direction="column" gap="1">
                  <Flex align="center" justify="between" gap="1">
                    <Text size="1" weight="medium" color="gray">
                      {t(
                        "settings.postProcessing.semanticRouter.minConfidence",
                        "Min Confidence",
                      )}
                    </Text>
                    <Text size="1" color="gray" className="tabular-nums">
                      0.30–0.95
                    </Text>
                  </Flex>
                  <TextField.Root
                    size="2"
                    type="number"
                    min={0.3}
                    max={0.95}
                    step={0.01}
                    value={minConfidenceText}
                    onChange={(e) => setMinConfidenceText(e.target.value)}
                    onBlur={handleBlurAutoSave}
                    className="tabular-nums"
                  />
                </Flex>

                <Flex direction="column" gap="1">
                  <Flex align="center" justify="between" gap="1">
                    <Text size="1" weight="medium" color="gray">
                      {t(
                        "settings.postProcessing.semanticRouter.minMargin",
                        "Min Margin",
                      )}
                    </Text>
                    <Text size="1" color="gray" className="tabular-nums">
                      0.01–0.50
                    </Text>
                  </Flex>
                  <TextField.Root
                    size="2"
                    type="number"
                    min={0.01}
                    max={0.5}
                    step={0.01}
                    value={minMarginText}
                    onChange={(e) => setMinMarginText(e.target.value)}
                    onBlur={handleBlurAutoSave}
                    className="tabular-nums"
                  />
                </Flex>

                <Flex direction="column" gap="1">
                  <Flex align="center" justify="between" gap="1">
                    <Text size="1" weight="medium" color="gray">
                      {t(
                        "settings.postProcessing.semanticRouter.timeoutMs",
                        "Timeout (ms)",
                      )}
                    </Text>
                    <Text size="1" color="gray" className="tabular-nums">
                      300–10000
                    </Text>
                  </Flex>
                  <TextField.Root
                    size="2"
                    type="number"
                    min={300}
                    max={10000}
                    step={50}
                    value={timeoutMsText}
                    onChange={(e) => setTimeoutMsText(e.target.value)}
                    onBlur={handleBlurAutoSave}
                    className="tabular-nums"
                  />
                </Flex>
              </Grid>

              {/* Save bar */}
              <Flex align="center" justify="end" gap="2">
                {justSaved && !isDirty && (
                  <Flex align="center" gap="1">
                    <IconCheck size={13} className="text-(--green-10)" />
                    <Text size="1" color="green">
                      {t(
                        "settings.postProcessing.semanticRouter.saved",
                        "Saved",
                      )}
                    </Text>
                  </Flex>
                )}
                {isDirty && (
                  <Text size="1" color="amber">
                    {t(
                      "settings.postProcessing.semanticRouter.unsaved",
                      "Unsaved changes",
                    )}
                  </Text>
                )}
                <Button
                  size="1"
                  variant={isDirty ? "solid" : "soft"}
                  color={isDirty ? "blue" : "gray"}
                  disabled={isSaving || !isDirty}
                  onClick={handleManualSave}
                  className="cursor-pointer"
                >
                  {t(
                    "settings.postProcessing.semanticRouter.saveConfig",
                    "Save",
                  )}
                </Button>
              </Flex>
            </>
          )}

          {/* Live Classification Test Bar */}
          <Flex
            direction="column"
            gap="2"
            className="pt-3 border-t border-(--gray-a4)"
          >
            <Flex align="center" gap="2" wrap="wrap">
              <Text size="1" weight="medium" color="gray" className="shrink-0">
                {t(
                  "settings.postProcessing.semanticRouter.liveTestTitle",
                  "Live Classification Test",
                )}
              </Text>
              {samplePrompts.map((sample) => (
                <button
                  key={sample.key}
                  type="button"
                  onClick={() => setTestText(sample.text)}
                  className="rounded-full border border-(--gray-a5) bg-(--color-panel-solid) px-2.5 py-0.5 text-xs text-(--gray-11) hover:border-(--accent-7) hover:text-(--accent-11) transition-colors cursor-pointer"
                >
                  {sample.text}
                </button>
              ))}
            </Flex>

            <Flex align="center" gap="2">
              <TextField.Root
                size="2"
                className="flex-1"
                value={testText}
                onChange={(e) => setTestText(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    void handleRunTest();
                  }
                }}
                placeholder={t(
                  "settings.postProcessing.semanticRouter.testInputPlaceholder",
                  "Enter sample transcribed text to classify…",
                )}
              />
              <Button
                size="2"
                variant="soft"
                onClick={() => void handleRunTest()}
                disabled={
                  isTesting ||
                  !testText.trim() ||
                  (isLocalOnnx ? !hasAnyLocalModel : !endpointUrl.trim())
                }
                className="shrink-0 cursor-pointer"
              >
                {isTesting ? (
                  <IconLoader2 size={14} className="animate-spin" />
                ) : (
                  <IconPlayerPlay size={14} />
                )}
                {isTesting
                  ? t(
                      "settings.postProcessing.semanticRouter.testing",
                      "Testing…",
                    )
                  : t(
                      "settings.postProcessing.semanticRouter.testButton",
                      "Test Classify",
                    )}
              </Button>
            </Flex>

            {testError && (
              <Box className="rounded-md border border-(--red-a5) bg-(--red-a2) px-3 py-2">
                <Text size="1" color="red" className="break-words">
                  {testError}
                </Text>
              </Box>
            )}

            {testResult && (
              <Box className="rounded-lg border border-(--gray-a4) bg-(--color-panel-solid) p-3">
                <Flex direction="column" gap="2">
                  {/* Result Summary Row */}
                  <Flex align="center" justify="between" gap="2" wrap="wrap">
                    <Flex align="center" gap="2" wrap="wrap">
                      {testResult.decided ? (
                        <Badge color="green" variant="soft" size="1">
                          {t(
                            "settings.postProcessing.semanticRouter.directRoute",
                            "Direct route: {{action}}",
                            {
                              action: getActionLabel(testResult.top_label),
                            },
                          )}
                        </Badge>
                      ) : (
                        <>
                          <Badge color="amber" variant="soft" size="1">
                            {t(
                              "settings.postProcessing.semanticRouter.fallbackToLlm",
                              "Fallback to LLM",
                            )}
                          </Badge>
                          {testResult.fallback_reason && (
                            <Text size="1" color="gray">
                              {getFallbackReasonLabel(
                                testResult.fallback_reason,
                              )}
                            </Text>
                          )}
                        </>
                      )}
                    </Flex>

                    <Flex align="center" gap="3" className="shrink-0">
                      <Text
                        size="1"
                        color="gray"
                        className="tabular-nums font-mono"
                      >
                        {t(
                          "settings.postProcessing.semanticRouter.marginLabel",
                          "Margin",
                        )}{" "}
                        {(testResult.margin * 100).toFixed(1)}%
                      </Text>
                      <Text
                        size="1"
                        color="gray"
                        className="tabular-nums font-mono"
                      >
                        {t(
                          "settings.postProcessing.semanticRouter.durationMs",
                          "{{ms}} ms",
                          { ms: testResult.duration_ms },
                        )}
                      </Text>
                    </Flex>
                  </Flex>

                  {/* 3 Horizontal Probability Bars */}
                  <Flex direction="column" gap="2">
                    {normalizedScores.map((item) => {
                      const pct = Math.max(
                        0,
                        Math.min(100, item.probability * 100),
                      );
                      const isTop = item.label === testResult.top_label;
                      return (
                        <Flex key={item.label} align="center" gap="2">
                          <Flex
                            align="center"
                            gap="1"
                            className="w-40 shrink-0 min-w-0"
                          >
                            <Text
                              size="1"
                              weight={isTop ? "medium" : "regular"}
                              className="truncate"
                            >
                              {getActionLabel(item.label)}
                            </Text>
                            <Text
                              size="1"
                              color="gray"
                              className="font-mono text-[10px] truncate"
                            >
                              {item.label}
                            </Text>
                          </Flex>

                          <Box className="flex-1 h-1.5 rounded-full bg-(--gray-a3) overflow-hidden">
                            <Box
                              className={`h-full rounded-full transition-all duration-200 ${getBarColorClass(
                                item.label,
                                testResult.top_label,
                                testResult.decided,
                              )}`}
                              style={{ width: `${pct.toFixed(1)}%` }}
                            />
                          </Box>

                          <Tooltip
                            content={t(
                              "settings.postProcessing.semanticRouter.rawScoreTooltip",
                              "Raw similarity score",
                            )}
                          >
                            <Text
                              size="1"
                              color={isTop ? undefined : "gray"}
                              weight={isTop ? "medium" : "regular"}
                              className="w-28 text-right shrink-0 tabular-nums font-mono"
                            >
                              {pct.toFixed(1)}%{" "}
                              <span className="text-(--gray-9)">
                                ({item.raw_score.toFixed(3)})
                              </span>
                            </Text>
                          </Tooltip>
                        </Flex>
                      );
                    })}
                  </Flex>
                </Flex>
              </Box>
            )}
          </Flex>

          {/* Optional LLM Fallback Slot when Semantic Router is Undecided / Timed Out */}
          <Flex
            align="center"
            justify="between"
            gap="2"
            pt="3"
            className="border-t border-(--gray-a4)"
          >
            <Flex direction="column" gap="1" className="min-w-0">
              <Flex align="center" gap="1">
                <Text size="1" weight="medium">
                  {t(
                    "settings.postProcessing.semanticRouter.fallbackLlmTitle",
                    "Fallback LLM intent model (optional)",
                  )}
                </Text>
                <TooltipIcon
                  text={t(
                    "settings.postProcessing.semanticRouter.fallbackLlmTitle",
                    "Fallback LLM intent model (optional)",
                  )}
                  description={t(
                    "settings.postProcessing.semanticRouter.fallbackLlmHint",
                    "Leave empty (recommended) to go straight to primary full polish on low confidence or timeout, avoiding extra LLM latency.",
                  )}
                />
              </Flex>
              <Text size="1" color="gray">
                {settings?.post_process_intent_model
                  ? t(
                      "settings.postProcessing.semanticRouter.fallbackLlmActiveNotice",
                      "Low confidence / timeout will fall back to this LLM for secondary intent check.",
                    )
                  : t(
                      "settings.postProcessing.semanticRouter.fallbackDirectNotice",
                      "Empty: low confidence / timeout proceeds directly to primary polish (fastest).",
                    )}
              </Text>
            </Flex>
            <Box className={INLINE_CHAIN_WRAPPER_CLASS}>
              <ModelChainSelector
                chain={settings?.post_process_intent_model ?? null}
                onChange={(chain) =>
                  void updateModelChain("post_process_intent_model", chain)
                }
                modelFilter={(m) => m.model_type === "text"}
                defaultStrategy="serial"
              />
            </Box>
          </Flex>
        </Flex>
      )}
    </Flex>
  );

  if (standalone) {
    return <Card className="p-4">{content}</Card>;
  }

  return (
    <Box className="rounded-lg border border-(--gray-a4) bg-(--gray-a2)/40 p-3">
      {content}
    </Box>
  );
};
