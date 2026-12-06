import {
  Badge,
  Box,
  Button,
  Dialog,
  Flex,
  Grid,
  ScrollArea,
  Select,
  Slider as RadixSlider,
  Switch,
  Text,
  TextArea,
  Tooltip,
} from "@radix-ui/themes";
import {
  IconArrowRight,
  IconBolt,
  IconChevronDown,
  IconChevronUp,
  IconPencil,
  IconPlus,
  IconRotate,
  IconStar,
  IconStarFilled,
} from "@tabler/icons-react";
import { invoke } from "@tauri-apps/api/core";
import React, { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import type { SemanticRouterBackend } from "../../../bindings";
import { useSettings } from "../../../hooks/useSettings";
import { getModelDisplayName } from "../../../lib/modelDisplay";
import { getModelTypeLabel } from "../../../lib/modelTypeUtils";
import type { CachedModel } from "../../../lib/types";
import { Card } from "../../ui/Card";
import { ModelChainSelector } from "../../ui/ModelChainSelector";
import { TooltipIcon } from "../../ui/TooltipIcon";
import { AppProfilesContextSettings } from "./AppProfilesContextSettings";

type ModelMode = "single" | "multi";

interface PostProcessingPanelProps {
  enabled: boolean;
}

const INLINE_CHAIN_WRAPPER_CLASS =
  "[&>.rt-Flex]:flex-row! [&>.rt-Flex]:items-center! [&>.rt-Flex]:gap-1.5!";

export const PostProcessingPanel: React.FC<PostProcessingPanelProps> = ({
  enabled,
}) => {
  const { t } = useTranslation();
  const {
    settings,
    updateSetting,
    updateModelChain,
    isUpdating,
    toggleMultiModelSelection,
  } = useSettings();

  const [isRoutingExpanded, setIsRoutingExpanded] = useState(false);
  const [multiPickerOpen, setMultiPickerOpen] = useState(false);
  const [litePromptOpen, setLitePromptOpen] = useState(false);
  const [litePromptContent, setLitePromptContent] = useState("");
  const [litePromptLoading, setLitePromptLoading] = useState(false);
  const [litePromptSaving, setLitePromptSaving] = useState(false);
  const [localBgeReady, setLocalBgeReady] = useState<boolean | null>(null);

  const semanticBackend: SemanticRouterBackend =
    settings?.semantic_router?.backend ?? "off";
  const semanticEndpointConfigured = Boolean(
    semanticBackend === "open_ai_embeddings"
      ? (
          settings?.semantic_router?.embeddings_endpoint_url ||
          settings?.semantic_router?.endpoint_url
        )?.trim()
      : semanticBackend === "classify_http"
        ? (
            settings?.semantic_router?.classify_endpoint_url ||
            settings?.semantic_router?.endpoint_url
          )?.trim()
        : settings?.semantic_router?.endpoint_url?.trim(),
  );

  useEffect(() => {
    if (semanticBackend !== "local_onnx") {
      setLocalBgeReady(null);
      return;
    }
    let cancelled = false;
    void invoke<{ downloaded: boolean }[]>("get_local_semantic_models_status")
      .then((list) => {
        if (!cancelled) {
          setLocalBgeReady(list.some((m) => m.downloaded));
        }
      })
      .catch(() => {
        if (!cancelled) setLocalBgeReady(false);
      });
    return () => {
      cancelled = true;
    };
  }, [semanticBackend, isRoutingExpanded]);

  const handleJumpToRouterModels = useCallback(() => {
    window.dispatchEvent(
      new CustomEvent("votype:navigate-section", {
        detail: { section: "models", modelsTab: "router" },
      }),
    );
  }, []);

  const handleSemanticBackendQuickSwitch = useCallback(
    async (nextBackend: string) => {
      const current = settings?.semantic_router;
      const targetBackend = nextBackend as SemanticRouterBackend;
      const embeddingsUrl =
        current?.embeddings_endpoint_url ||
        (current?.backend === "open_ai_embeddings"
          ? (current?.endpoint_url ?? "")
          : "");
      const embeddingsKey =
        current?.embeddings_api_key ||
        (current?.backend === "open_ai_embeddings"
          ? (current?.api_key ?? "")
          : "");
      const classifyUrl =
        current?.classify_endpoint_url ||
        (current?.backend === "classify_http"
          ? (current?.endpoint_url ?? "")
          : "");
      const classifyKey =
        current?.classify_api_key ||
        (current?.backend === "classify_http" ? (current?.api_key ?? "") : "");

      await updateSetting("semantic_router", {
        backend: targetBackend,
        endpoint_url:
          targetBackend === "open_ai_embeddings"
            ? embeddingsUrl
            : targetBackend === "classify_http"
              ? classifyUrl
              : (current?.endpoint_url ?? ""),
        api_key:
          targetBackend === "open_ai_embeddings"
            ? embeddingsKey
            : targetBackend === "classify_http"
              ? classifyKey
              : (current?.api_key ?? ""),
        model_id: current?.model_id ?? "",
        embeddings_endpoint_url: embeddingsUrl,
        embeddings_api_key: embeddingsKey,
        classify_endpoint_url: classifyUrl,
        classify_api_key: classifyKey,
        min_confidence: current?.min_confidence ?? 0.55,
        min_margin: current?.min_margin ?? 0.08,
        timeout_ms: current?.timeout_ms ?? 3500,
      });
    },
    [settings?.semantic_router, updateSetting],
  );

  const handleOpenLitePromptEditor = useCallback(async () => {
    setLitePromptOpen(true);
    setLitePromptLoading(true);
    try {
      const content = await invoke<string>("get_system_prompt_content", {
        id: "system_lite_polish",
      });
      setLitePromptContent(content);
    } catch (err) {
      toast.error(
        t(
          "settings.postProcessing.litePolish.loadFailed",
          "Failed to load lite polish prompt",
        ),
      );
      console.error("Failed to load system_lite_polish:", err);
    } finally {
      setLitePromptLoading(false);
    }
  }, [t]);

  const handleSaveLitePrompt = useCallback(async () => {
    if (!litePromptContent.trim() || litePromptSaving) return;
    setLitePromptSaving(true);
    try {
      await invoke("save_system_prompt_content", {
        id: "system_lite_polish",
        content: litePromptContent,
      });
      toast.success(
        t(
          "settings.postProcessing.litePolish.saved",
          "Lite polish prompt saved",
        ),
      );
      setLitePromptOpen(false);
    } catch (err) {
      toast.error(
        t(
          "settings.postProcessing.litePolish.saveFailed",
          "Failed to save lite polish prompt",
        ),
      );
      console.error("Failed to save system_lite_polish:", err);
    } finally {
      setLitePromptSaving(false);
    }
  }, [litePromptContent, litePromptSaving, t]);

  const handleResetLitePrompt = useCallback(async () => {
    if (litePromptSaving) return;
    setLitePromptSaving(true);
    try {
      const resetContent = await invoke<string>("reset_system_prompt_content", {
        id: "system_lite_polish",
      });
      setLitePromptContent(resetContent);
      toast.success(
        t(
          "settings.postProcessing.litePolish.resetDone",
          "Restored default lite polish prompt",
        ),
      );
    } catch (err) {
      toast.error(
        t(
          "settings.postProcessing.litePolish.resetFailed",
          "Failed to reset lite polish prompt",
        ),
      );
      console.error("Failed to reset system_lite_polish:", err);
    } finally {
      setLitePromptSaving(false);
    }
  }, [litePromptSaving, t]);

  const smartRoutingEnabled = settings?.length_routing_enabled ?? false;
  const semanticRouterActive =
    smartRoutingEnabled &&
    Boolean(
      settings?.semantic_router?.backend &&
        settings.semantic_router.backend !== "off",
    );
  const multiModelEnabled = settings?.multi_model_post_process_enabled ?? false;
  const modelMode: ModelMode = multiModelEnabled ? "multi" : "single";
  const threshold = settings?.length_routing_threshold ?? 100;
  const expertMode = settings?.expert_mode ?? false;
  const multiModelSelectedIds = useMemo(
    () => settings?.multi_model_selected_ids ?? [],
    [settings?.multi_model_selected_ids],
  );
  const multiModelStrategy = settings?.multi_model_strategy ?? "manual";
  const multiModelPreferredId = settings?.multi_model_preferred_id ?? null;

  const textModels: CachedModel[] = useMemo(
    () =>
      (settings?.cached_models ?? []).filter((m) => m.model_type === "text"),
    [settings?.cached_models],
  );

  const providerMap = useMemo(() => {
    const map: Record<string, string> = {};
    settings?.post_process_providers?.forEach((p) => {
      map[p.id] = p.label;
    });
    return map;
  }, [settings?.post_process_providers]);

  const groupedTextModels = useMemo(() => {
    return textModels.reduce<Record<string, CachedModel[]>>((groups, model) => {
      const key = model.provider_id;
      if (!groups[key]) groups[key] = [];
      groups[key].push(model);
      return groups;
    }, {});
  }, [textModels]);

  const handleToggle = useCallback(
    (key: "post_process_enabled" | "length_routing_enabled") =>
      async (checked: boolean) => {
        await updateSetting(key, checked);
      },
    [updateSetting],
  );

  const handleJumpToModels = useCallback(() => {
    window.dispatchEvent(
      new CustomEvent("votype:navigate-section", {
        detail: { section: "models", modelsTab: "llm" },
      }),
    );
  }, []);

  const multiStrategyOptions: {
    value: "manual" | "race" | "lazy";
    label: string;
    hint: string;
  }[] = useMemo(
    () => [
      {
        value: "manual",
        label: t(
          "settings.postProcessing.textModelMode.multiStrategyManual",
          "Manual",
        ),
        hint: t(
          "settings.postProcessing.textModelMode.multiStrategyManualHint",
          "Show all candidates for manual selection",
        ),
      },
      {
        value: "race",
        label: t(
          "settings.postProcessing.textModelMode.multiStrategyRaceShort",
          "Race",
        ),
        hint: t(
          "settings.postProcessing.textModelMode.multiStrategyRaceHint",
          "Use the first available result",
        ),
      },
      {
        value: "lazy",
        label: t(
          "settings.postProcessing.textModelMode.multiStrategyLazyShort",
          "Lazy",
        ),
        hint: t(
          "settings.postProcessing.textModelMode.multiStrategyLazyHint",
          "Wait for preferred model, auto-select on timeout",
        ),
      },
    ],
    [t],
  );

  const modeOptions: {
    value: ModelMode;
    label: string;
    hint: string;
  }[] = useMemo(
    () => [
      {
        value: "single",
        label: t("settings.postProcessing.textModelMode.single", "Single"),
        hint: t(
          "settings.postProcessing.textModelMode.singleHint",
          "Use one model for all text processing",
        ),
      },
      {
        value: "multi",
        label: t("settings.postProcessing.textModelMode.multi", "Multi"),
        hint: t(
          "settings.postProcessing.textModelMode.multiHint",
          "Run multiple models in parallel for comparison or speed",
        ),
      },
    ],
    [t],
  );

  return (
    <>
      <Card
        shadow="sm"
        className="px-4! py-3! border border-(--gray-a4) rounded-xl"
      >
        {!enabled ? (
          <Flex align="center" justify="between" gap="3" wrap="wrap">
            <Flex align="center" gap="3" wrap="wrap" className="min-w-0">
              <Flex align="center" gap="2" className="shrink-0">
                <Switch
                  size="1"
                  checked={settings?.post_process_enabled ?? false}
                  disabled={isUpdating("post_process_enabled")}
                  onCheckedChange={handleToggle("post_process_enabled")}
                />
                <Text size="2" weight="bold">
                  {t(
                    "settings.modelsWorkbench.postProcessing.title",
                    "AI Post-Processing",
                  )}
                </Text>
              </Flex>
              <Text size="2" color="gray" className="truncate">
                {t(
                  "settings.modelsWorkbench.postProcessing.disabledHint",
                  "AI post-processing is disabled. Transcribed text will be output directly.",
                )}
              </Text>
            </Flex>

            <Button
              size="1"
              variant="ghost"
              color="gray"
              onClick={handleJumpToModels}
              className="shrink-0 cursor-pointer"
            >
              {t(
                "settings.modelsWorkbench.postProcessing.manageModels",
                "Manage Models",
              )}
              <IconArrowRight size={13} />
            </Button>
          </Flex>
        ) : (
          <Box>
            {/* Row 1: Compact 52px Pipeline Control Bar */}
            <Flex align="center" justify="between" gap="3" wrap="wrap">
              {/* Left primary controls */}
              <Flex align="center" gap="3" wrap="wrap" className="min-w-0">
                <Flex align="center" gap="2" className="shrink-0">
                  <Switch
                    size="1"
                    checked={settings?.post_process_enabled ?? true}
                    disabled={isUpdating("post_process_enabled")}
                    onCheckedChange={handleToggle("post_process_enabled")}
                  />
                  <Text size="2" weight="bold">
                    {t(
                      "settings.modelsWorkbench.postProcessing.title",
                      "AI Post-Processing",
                    )}
                  </Text>
                </Flex>

                <span
                  className="h-4 w-px bg-(--gray-a5) shrink-0"
                  aria-hidden="true"
                />

                {/* [ Single | Multi ] compact segmented capsule */}
                <Flex
                  align="center"
                  gap="0"
                  className="rounded-md bg-(--gray-a3) p-0.5 shrink-0"
                >
                  {modeOptions.map((m) => (
                    <Tooltip key={m.value} content={m.hint}>
                      <button
                        type="button"
                        onClick={() => {
                          if (m.value !== modelMode) {
                            void updateSetting(
                              "multi_model_post_process_enabled",
                              m.value === "multi",
                            );
                          }
                        }}
                        className={`rounded-md transition-all duration-150 cursor-pointer whitespace-nowrap ${
                          modelMode === m.value
                            ? "bg-(--color-panel-solid) shadow-sm px-2.5 py-0.5 text-xs font-semibold text-(--gray-12)"
                            : "px-2 py-0.5 text-xs font-medium text-(--gray-9) hover:text-(--gray-11)"
                        }`}
                      >
                        {m.label}
                      </button>
                    </Tooltip>
                  ))}
                </Flex>

                {/* In-place Primary Model / Multi-Model Controls */}
                {modelMode === "single" ? (
                  textModels.length > 0 ? (
                    <Box className={INLINE_CHAIN_WRAPPER_CLASS}>
                      <ModelChainSelector
                        chain={settings?.selected_prompt_model ?? null}
                        onChange={(chain) =>
                          void updateModelChain("selected_prompt_model", chain)
                        }
                        modelFilter={(m) => m.model_type === "text"}
                        defaultStrategy="staggered"
                      />
                    </Box>
                  ) : (
                    <Button
                      size="1"
                      variant="soft"
                      onClick={handleJumpToModels}
                      className="cursor-pointer shrink-0"
                    >
                      <IconPlus size={13} />
                      {t(
                        "settings.modelsWorkbench.postProcessing.addTextModel",
                        "Add Text Model",
                      )}
                    </Button>
                  )
                ) : (
                  <Flex align="center" gap="2" wrap="wrap">
                    {/* Multi-model strategy pills */}
                    <Flex
                      align="center"
                      gap="0"
                      className="rounded-full border border-(--gray-a5) bg-(--gray-a2) p-0.5 shrink-0"
                    >
                      {multiStrategyOptions.map((item) => {
                        const selected = multiModelStrategy === item.value;
                        return (
                          <Tooltip key={item.value} content={item.hint}>
                            <button
                              type="button"
                              onClick={() =>
                                void updateSetting(
                                  "multi_model_strategy",
                                  item.value,
                                )
                              }
                              disabled={isUpdating("multi_model_strategy")}
                              className={`rounded-full px-2.5 py-0.5 text-xs font-medium transition-colors cursor-pointer whitespace-nowrap ${
                                selected
                                  ? "bg-(--accent-9) text-white"
                                  : "text-(--gray-11) hover:bg-(--gray-a4)"
                              }`}
                            >
                              {item.label}
                            </button>
                          </Tooltip>
                        );
                      })}
                    </Flex>

                    {/* Selected model badges (click to toggle preferred star) */}
                    {multiModelSelectedIds.length > 0 && (
                      <Flex gap="1" wrap="wrap" align="center">
                        {multiModelSelectedIds.map((id) => {
                          const model = textModels.find((m) => m.id === id);
                          if (!model) return null;
                          const isPreferred =
                            multiModelPreferredId === id ||
                            (!multiModelPreferredId &&
                              multiModelSelectedIds[0] === id);
                          return (
                            <Tooltip
                              key={id}
                              content={
                                isPreferred
                                  ? t(
                                      "settings.postProcessing.textModelMode.preferredModel",
                                      "Preferred",
                                    )
                                  : t(
                                      "settings.postProcessing.textModelMode.setAsPreferred",
                                      "Click to set as preferred",
                                    )
                              }
                            >
                              <Badge
                                color={isPreferred ? "amber" : "blue"}
                                variant={isPreferred ? "solid" : "soft"}
                                size="1"
                                style={{ cursor: "pointer" }}
                                onClick={() =>
                                  void updateSetting(
                                    "multi_model_preferred_id",
                                    isPreferred && multiModelPreferredId
                                      ? null
                                      : id,
                                  )
                                }
                              >
                                {isPreferred ? "★ " : ""}
                                {getModelDisplayName(model)}
                              </Badge>
                            </Tooltip>
                          );
                        })}
                      </Flex>
                    )}

                    <Button
                      size="1"
                      variant="soft"
                      color="gray"
                      onClick={() => setMultiPickerOpen(true)}
                      className="cursor-pointer shrink-0"
                    >
                      <IconPlus size={13} />
                      {t(
                        "settings.postProcessing.textModelMode.selectModelsTitle",
                        "Select models",
                      )}
                    </Button>
                  </Flex>
                )}
              </Flex>

              {/* Right expand trigger group */}
              <Flex align="center" gap="2" className="shrink-0">
                {smartRoutingEnabled && (
                  <Badge size="1" color="green" variant="soft">
                    {t(
                      "settings.modelsWorkbench.postProcessing.smartRoutingActive",
                      "Smart Routing On",
                    )}
                  </Badge>
                )}
                {semanticRouterActive && (
                  <Badge size="1" color="blue" variant="soft">
                    {t(
                      "settings.modelsWorkbench.postProcessing.semanticRouterActive",
                      "Semantic Fast",
                    )}
                  </Badge>
                )}
                <Button
                  size="1"
                  variant={isRoutingExpanded ? "soft" : "surface"}
                  color={isRoutingExpanded ? "blue" : "gray"}
                  aria-expanded={isRoutingExpanded}
                  onClick={() => setIsRoutingExpanded((prev) => !prev)}
                  className="cursor-pointer"
                >
                  <IconBolt size={13} />
                  {t(
                    "settings.modelsWorkbench.postProcessing.routingSettings",
                    "Routing & Slots",
                  )}
                  {isRoutingExpanded ? (
                    <IconChevronUp size={13} />
                  ) : (
                    <IconChevronDown size={13} />
                  )}
                </Button>
              </Flex>
            </Flex>

            {/* Row 2: On-demand Expandable Routing & Dedicated Slots Panel */}
            {isRoutingExpanded && (
              <Flex
                direction="column"
                gap="3"
                className="mt-3 pt-3 border-t border-(--gray-a4)"
              >
                {/* Section 1: Smart Routing */}
                <Flex direction="column" gap="2">
                  <Flex align="center" justify="between" gap="3">
                    <Flex align="center" gap="2">
                      <IconBolt
                        size={15}
                        className="text-(--amber-10) shrink-0"
                      />
                      <Text size="2" weight="medium">
                        {t(
                          "settings.postProcessing.smartRouting.title",
                          "Smart Routing",
                        )}
                      </Text>
                      <TooltipIcon
                        text={t(
                          "settings.postProcessing.smartRouting.title",
                          "Smart Routing",
                        )}
                        description={t(
                          "settings.postProcessing.smartRouting.hint",
                          "Automatically reuse previous results for identical text, and use a lightweight model to determine whether short text needs polishing — reducing token cost and latency.",
                        )}
                      />
                    </Flex>
                    <Switch
                      size="1"
                      checked={smartRoutingEnabled}
                      disabled={isUpdating("length_routing_enabled")}
                      onCheckedChange={handleToggle("length_routing_enabled")}
                    />
                  </Flex>

                  {smartRoutingEnabled && (
                    <Box className="rounded-lg border border-(--gray-a4) bg-(--gray-a2)/60 p-3">
                      <Grid
                        columns={{ initial: "1", sm: "2" }}
                        gap="3"
                        align="center"
                      >
                        <Flex align="center" justify="between" gap="3">
                          <Text
                            size="2"
                            weight="medium"
                            className="whitespace-nowrap"
                          >
                            {t(
                              "settings.postProcessing.smartRouting.shortText",
                              "Short text",
                            )}{" "}
                            ≤ {threshold}
                          </Text>
                          <Flex
                            align="center"
                            gap="2"
                            className="flex-1 max-w-[180px]"
                          >
                            <RadixSlider
                              value={[threshold]}
                              onValueChange={(v) =>
                                void updateSetting(
                                  "length_routing_threshold",
                                  v[0],
                                )
                              }
                              size="1"
                              min={5}
                              max={150}
                              step={1}
                            />
                            <Text
                              size="1"
                              weight="medium"
                              color="gray"
                              className="w-7 text-right shrink-0 tabular-nums"
                            >
                              {threshold}
                            </Text>
                          </Flex>
                        </Flex>
                      </Grid>
                    </Box>
                  )}
                </Flex>

                {/* Section 2: Dedicated Model Slots (Compact Single-Row Cards) */}
                <Grid columns={{ initial: "1", sm: "2" }} gap="3">
                  {/* Intent Routing Slot (Links to Models -> Intent Routing for model download/config) */}
                  <Box className="p-3 rounded-lg border border-(--gray-a4) bg-(--gray-a2)/40">
                    <Flex align="center" justify="between" gap="2" wrap="wrap">
                      <Flex align="center" gap="2" className="min-w-0">
                        <Text size="2" weight="medium" className="shrink-0">
                          {t(
                            "settings.postProcessing.semanticRouter.slotTitle",
                            "Intent routing",
                          )}
                        </Text>
                        <TooltipIcon
                          text={t(
                            "settings.postProcessing.semanticRouter.slotTitle",
                            "Intent routing",
                          )}
                          description={t(
                            "settings.postProcessing.semanticRouter.hint",
                            "Decides whether short speech uses pass-through, lite polish, or full polish.",
                          )}
                        />
                        {semanticBackend === "local_onnx" &&
                          localBgeReady !== null && (
                            <Badge
                              size="1"
                              variant="soft"
                              color={localBgeReady ? "green" : "amber"}
                            >
                              {localBgeReady
                                ? t(
                                    "settings.postProcessing.semanticRouter.statusReady",
                                    "Ready",
                                  )
                                : t(
                                    "settings.postProcessing.semanticRouter.statusNeedsDownload",
                                    "Not downloaded",
                                  )}
                            </Badge>
                          )}
                        {(semanticBackend === "open_ai_embeddings" ||
                          semanticBackend === "classify_http") && (
                          <Badge
                            size="1"
                            variant="soft"
                            color={
                              semanticEndpointConfigured ? "green" : "amber"
                            }
                          >
                            {semanticEndpointConfigured
                              ? t(
                                  "settings.postProcessing.semanticRouter.statusConfigured",
                                  "Configured",
                                )
                              : t(
                                  "settings.postProcessing.semanticRouter.statusNeedsConfig",
                                  "Not configured",
                                )}
                          </Badge>
                        )}
                      </Flex>

                      <Flex align="center" gap="2" className="shrink-0">
                        <Select.Root
                          size="1"
                          value={semanticBackend}
                          onValueChange={(v) =>
                            void handleSemanticBackendQuickSwitch(v)
                          }
                          disabled={isUpdating("semantic_router")}
                        >
                          <Select.Trigger className="cursor-pointer" />
                          <Select.Content position="popper">
                            <Select.Item value="local_onnx">
                              {t(
                                "settings.postProcessing.semanticRouter.shortLocalBge",
                                "Local BGE",
                              )}
                            </Select.Item>
                            <Select.Item value="open_ai_embeddings">
                              {t(
                                "settings.postProcessing.semanticRouter.shortEmbeddings",
                                "Embeddings",
                              )}
                            </Select.Item>
                            {(expertMode ||
                              semanticBackend === "classify_http") && (
                              <Select.Item value="classify_http">
                                {t(
                                  "settings.postProcessing.semanticRouter.shortClassify",
                                  "/classify",
                                )}
                              </Select.Item>
                            )}
                            <Select.Item value="off">
                              {t(
                                "settings.postProcessing.semanticRouter.shortLlm",
                                "LLM Model",
                              )}
                            </Select.Item>
                          </Select.Content>
                        </Select.Root>

                        {semanticBackend === "off" ? (
                          <Box className={INLINE_CHAIN_WRAPPER_CLASS}>
                            <ModelChainSelector
                              chain={
                                settings?.post_process_intent_model ?? null
                              }
                              onChange={(chain) =>
                                void updateModelChain(
                                  "post_process_intent_model",
                                  chain,
                                )
                              }
                              modelFilter={(m) => m.model_type === "text"}
                              defaultStrategy="serial"
                            />
                          </Box>
                        ) : (
                          <Button
                            size="1"
                            variant="soft"
                            color={
                              (semanticBackend === "local_onnx" &&
                                localBgeReady === false) ||
                              (semanticBackend !== "local_onnx" &&
                                !semanticEndpointConfigured)
                                ? "blue"
                                : "gray"
                            }
                            onClick={handleJumpToRouterModels}
                            className="cursor-pointer"
                          >
                            {semanticBackend === "local_onnx" &&
                            localBgeReady === false
                              ? t(
                                  "settings.postProcessing.semanticRouter.goDownload",
                                  "Download",
                                )
                              : t(
                                  "settings.postProcessing.semanticRouter.goConfigure",
                                  "Configure",
                                )}
                            <IconArrowRight size={13} />
                          </Button>
                        )}
                      </Flex>
                    </Flex>
                  </Box>

                  <Box className="p-3 rounded-lg border border-(--gray-a4) bg-(--gray-a2)/40">
                    <Flex align="center" justify="between" gap="2">
                      <Flex align="center" gap="1" className="min-w-0">
                        <Text size="2" weight="medium" className="truncate">
                          {t(
                            "settings.postProcessing.litePolish.title",
                            "Lite polish model",
                          )}
                        </Text>
                        <TooltipIcon
                          text={t(
                            "settings.postProcessing.litePolish.title",
                            "Lite polish model",
                          )}
                          description={t(
                            "settings.postProcessing.litePolish.hint",
                            "Lightweight model used when smart routing selects lite_polish (minor filler/punctuation cleanup). Falls back to the default model if unset.",
                          )}
                        />
                        {expertMode && (
                          <Tooltip
                            content={t(
                              "settings.postProcessing.litePolish.editPrompt",
                              "Edit lite polish prompt",
                            )}
                          >
                            <Button
                              size="1"
                              variant="ghost"
                              color="gray"
                              onClick={() => void handleOpenLitePromptEditor()}
                              className="cursor-pointer px-1.5"
                            >
                              <IconPencil size={13} />
                              <Text size="1">
                                {t(
                                  "settings.postProcessing.litePolish.promptBtn",
                                  "Prompt",
                                )}
                              </Text>
                            </Button>
                          </Tooltip>
                        )}
                      </Flex>
                      <Box className={INLINE_CHAIN_WRAPPER_CLASS}>
                        <ModelChainSelector
                          chain={settings?.length_routing_short_model ?? null}
                          onChange={(chain) =>
                            void updateModelChain(
                              "length_routing_short_model",
                              chain,
                            )
                          }
                          modelFilter={(m) => m.model_type === "text"}
                          defaultStrategy="serial"
                        />
                      </Box>
                    </Flex>
                  </Box>

                  {expertMode && (
                    <Box className="p-3 rounded-lg border border-(--gray-a4) bg-(--gray-a2)/40">
                      <Flex align="center" justify="between" gap="2">
                        <Flex align="center" gap="1">
                          <Text size="2" weight="medium">
                            {t(
                              "settings.postProcessing.translationModel.title",
                              "Translation model",
                            )}
                          </Text>
                          <TooltipIcon
                            text={t(
                              "settings.postProcessing.translationModel.title",
                              "Translation model",
                            )}
                            description={t(
                              "settings.postProcessing.translationModel.hint",
                              "Used by insert-before-translation. Leave empty to fall back to the intent model, then the default post-processing model.",
                            )}
                          />
                        </Flex>
                        <Box className={INLINE_CHAIN_WRAPPER_CLASS}>
                          <ModelChainSelector
                            chain={
                              settings?.post_process_translation_model ?? null
                            }
                            displayChain={
                              settings?.post_process_translation_model ??
                              settings?.post_process_intent_model ??
                              null
                            }
                            onChange={(chain) =>
                              void updateModelChain(
                                "post_process_translation_model",
                                chain,
                              )
                            }
                            modelFilter={(m) => m.model_type === "text"}
                            defaultStrategy="serial"
                          />
                        </Box>
                      </Flex>
                    </Box>
                  )}
                </Grid>

                {/* Section 3: App Context Auto-Injection */}
                <AppProfilesContextSettings
                  descriptionMode="inline"
                  grouped={true}
                />
              </Flex>
            )}
          </Box>
        )}
      </Card>

      {/* Multi-model picker — kept outside conditional branches so toggling count
          below 2 (which auto-disables multi mode) does not unmount the dialog. */}
      <Dialog.Root open={multiPickerOpen} onOpenChange={setMultiPickerOpen}>
        <Dialog.Content
          style={{
            maxWidth: 600,
            width: "90vw",
            padding: 0,
            overflow: "hidden",
          }}
        >
          <Box px="5" pt="5" pb="3">
            <Dialog.Title>
              {t(
                "settings.postProcessing.textModelMode.selectModelsTitle",
                "Select models",
              )}
            </Dialog.Title>
            <Dialog.Description size="2" color="gray">
              {t(
                "settings.postProcessing.textModelMode.selectModelsDescription",
                "Choose models for parallel processing. Click the star to set preferred model.",
              )}
            </Dialog.Description>
          </Box>
          <ScrollArea
            style={{
              maxHeight: "60vh",
              paddingLeft: 20,
              paddingRight: 20,
            }}
            scrollbars="vertical"
          >
            {textModels.length === 0 ? (
              <Flex
                direction="column"
                align="center"
                gap="3"
                className="py-8 text-center"
              >
                <Text size="2" color="gray">
                  {t(
                    "settings.postProcessing.textModelMode.noneSelected",
                    "No models selected",
                  )}
                </Text>
                <Button
                  size="1"
                  variant="soft"
                  onClick={() => {
                    setMultiPickerOpen(false);
                    handleJumpToModels();
                  }}
                  className="cursor-pointer"
                >
                  <IconPlus size={13} />
                  {t(
                    "settings.modelsWorkbench.postProcessing.addTextModel",
                    "Add Text Model",
                  )}
                </Button>
              </Flex>
            ) : (
              <Flex direction="column" gap="4" className="pb-2">
                {Object.entries(groupedTextModels).map(
                  ([providerId, models]) => (
                    <Flex key={providerId} direction="column" gap="2">
                      <Text
                        size="1"
                        weight="medium"
                        color="gray"
                        style={{
                          textTransform: "uppercase",
                          letterSpacing: "0.05em",
                        }}
                      >
                        {providerMap[providerId] ?? providerId}
                      </Text>
                      <Grid columns={{ initial: "2", sm: "3" }} gap="2">
                        {models.map((model) => {
                          const isSelected = multiModelSelectedIds.includes(
                            model.id,
                          );
                          const isPreferred =
                            multiModelPreferredId === model.id ||
                            (!multiModelPreferredId &&
                              multiModelSelectedIds[0] === model.id);
                          return (
                            <Flex
                              key={model.id}
                              direction="column"
                              className={`relative rounded-lg px-3 py-2.5 cursor-pointer transition-all ${
                                isSelected
                                  ? "bg-(--accent-a2) border-2 border-(--accent-7) shadow-sm"
                                  : "bg-(--gray-a2) border-2 border-transparent hover:border-(--gray-a6)"
                              }`}
                              onClick={() => {
                                void toggleMultiModelSelection(
                                  model.id,
                                  !isSelected,
                                );
                              }}
                            >
                              <Text
                                size="2"
                                weight="medium"
                                style={{ lineHeight: 1.3 }}
                              >
                                {getModelDisplayName(model)}
                              </Text>
                              <Text size="1" color="gray" className="mt-0.5">
                                {getModelTypeLabel(model.model_type)}
                              </Text>
                              {isSelected && (
                                <Tooltip
                                  content={
                                    isPreferred
                                      ? t(
                                          "settings.postProcessing.textModelMode.preferredModel",
                                          "Preferred",
                                        )
                                      : t(
                                          "settings.postProcessing.textModelMode.setAsPreferred",
                                          "Set as preferred",
                                        )
                                  }
                                >
                                  <button
                                    type="button"
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      void updateSetting(
                                        "multi_model_preferred_id",
                                        isPreferred && multiModelPreferredId
                                          ? null
                                          : model.id,
                                      );
                                    }}
                                    className="absolute top-1.5 right-1.5 cursor-pointer p-0.5 rounded hover:bg-(--gray-a3) transition-colors"
                                  >
                                    {isPreferred ? (
                                      <IconStarFilled
                                        size={14}
                                        className="text-amber-500"
                                      />
                                    ) : (
                                      <IconStar
                                        size={14}
                                        className="text-(--gray-7)"
                                      />
                                    )}
                                  </button>
                                </Tooltip>
                              )}
                            </Flex>
                          );
                        })}
                      </Grid>
                    </Flex>
                  ),
                )}
              </Flex>
            )}
          </ScrollArea>
          <Flex
            justify="between"
            align="center"
            px="5"
            py="3"
            style={{ borderTop: "1px solid var(--gray-a4)" }}
          >
            <Text size="1" color="gray">
              {multiModelSelectedIds.length > 0
                ? t(
                    "settings.postProcessing.textModelMode.selectedCount",
                    "{{count}} selected",
                    { count: multiModelSelectedIds.length },
                  )
                : t(
                    "settings.postProcessing.textModelMode.noneSelected",
                    "No models selected",
                  )}
            </Text>
            <Dialog.Close>
              <button
                type="button"
                className="rounded-md bg-(--accent-9) text-white px-4 py-1.5 text-sm font-medium hover:bg-(--accent-10) transition-colors cursor-pointer"
              >
                {t("common.done", "Done")}
              </button>
            </Dialog.Close>
          </Flex>
        </Dialog.Content>
      </Dialog.Root>

      {/* Lite Polish System Prompt Editor Dialog */}
      <Dialog.Root open={litePromptOpen} onOpenChange={setLitePromptOpen}>
        <Dialog.Content maxWidth="540px">
          <Dialog.Title>
            {t(
              "settings.postProcessing.litePolish.dialogTitle",
              "Edit Lite Polish Prompt",
            )}
          </Dialog.Title>
          <Dialog.Description size="2" color="gray" mb="3">
            {t(
              "settings.postProcessing.litePolish.dialogDesc",
              "Used for lightweight cleanup (filler words, repetition, punctuation). Scenario micro-hints for chat and coding/terminal are appended automatically.",
            )}
          </Dialog.Description>

          <TextArea
            rows={10}
            value={litePromptContent}
            disabled={litePromptLoading || litePromptSaving}
            onChange={(e) => setLitePromptContent(e.target.value)}
            className="font-mono text-xs"
          />

          <Flex justify="between" align="center" gap="2" mt="4">
            <Button
              size="2"
              variant="soft"
              color="gray"
              disabled={litePromptLoading || litePromptSaving}
              onClick={() => void handleResetLitePrompt()}
              className="cursor-pointer"
            >
              <IconRotate size={14} />
              {t(
                "settings.postProcessing.litePolish.resetDefault",
                "Restore Default",
              )}
            </Button>

            <Flex align="center" gap="2">
              <Dialog.Close>
                <Button
                  size="2"
                  variant="soft"
                  color="gray"
                  className="cursor-pointer"
                >
                  {t("common.cancel", "Cancel")}
                </Button>
              </Dialog.Close>
              <Button
                size="2"
                variant="solid"
                disabled={
                  litePromptLoading ||
                  litePromptSaving ||
                  !litePromptContent.trim()
                }
                onClick={() => void handleSaveLitePrompt()}
                className="cursor-pointer"
              >
                {t("common.save", "Save")}
              </Button>
            </Flex>
          </Flex>
        </Dialog.Content>
      </Dialog.Root>
    </>
  );
};
