import { Badge, Flex, Select, Separator, Switch, Text } from "@radix-ui/themes";
import { IconMicrophone } from "@tabler/icons-react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import React, { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { LANGUAGE_DETECTOR_ID } from "../../../hooks/useLanguageDetector";
import { useSettings } from "../../../hooks/useSettings";
import { getModelDisplayName } from "../../../lib/modelDisplay";
import type {
  ModelInfo,
  ModelStateEvent,
  PostProcessProvider,
} from "../../../lib/types";
import { getTranslatedModelName } from "../../../lib/utils/modelTranslation";
import { AsrFallbackSelector } from "../../model-selector/AsrFallbackSelector";
import { Card } from "../../ui/Card";

const DEFAULT_PUNCTUATION_MODEL_ID =
  "punct-zh-en-ct-transformer-2024-04-12-int8";

export interface ActiveEnginesOverviewProps {
  activeTab?: "asr" | "llm";
  onSelectTab?: (tab: "asr" | "llm") => void;
}

export const AsrActiveEngineBar: React.FC<ActiveEnginesOverviewProps> = () => {
  const { t } = useTranslation();
  const {
    settings,
    updateSetting,
    updateModelChain,
    refreshSettings,
    toggleOnlineAsr,
    selectAsrModel,
    isUpdating,
  } = useSettings();

  const [offlineModels, setOfflineModels] = useState<ModelInfo[]>([]);
  const [currentLocalModelId, setCurrentLocalModelId] = useState<string>(
    settings?.selected_model ?? "",
  );
  const [isSwitchingAsr, setIsSwitchingAsr] = useState(false);
  const [isDownloadingPunctuation, setIsDownloadingPunctuation] =
    useState(false);

  const loadOfflineModels = useCallback(async () => {
    try {
      const list = await invoke<ModelInfo[]>("get_available_models");
      setOfflineModels(list);
    } catch (err) {
      console.error("Failed to load offline ASR models:", err);
    }
  }, []);

  const loadCurrentLocalModel = useCallback(async () => {
    try {
      const current = await invoke<string>("get_current_model");
      setCurrentLocalModelId(current);
    } catch (err) {
      console.error("Failed to load current ASR model:", err);
    }
  }, []);

  useEffect(() => {
    if (settings?.selected_model) {
      setCurrentLocalModelId(settings.selected_model);
    }
  }, [settings?.selected_model]);

  useEffect(() => {
    let disposed = false;
    void loadOfflineModels();
    void loadCurrentLocalModel();

    const unlisteners: Array<Promise<() => void>> = [
      listen<ModelStateEvent>("model-state-changed", (event) => {
        if (disposed) return;
        const { event_type, model_id } = event.payload;
        if (event_type === "loading_completed" && model_id) {
          setCurrentLocalModelId(model_id);
          void refreshSettings();
        }
        void loadOfflineModels();
        void loadCurrentLocalModel();
      }),
      listen<string>("model-download-complete", () => {
        if (disposed) return;
        void loadOfflineModels();
      }),
      listen<string>("model-extraction-completed", () => {
        if (disposed) return;
        void loadOfflineModels();
      }),
      listen("models-updated", () => {
        if (disposed) return;
        void loadOfflineModels();
        void loadCurrentLocalModel();
      }),
    ];

    return () => {
      disposed = true;
      unlisteners.forEach((p) => {
        void p.then((fn) => fn());
      });
    };
  }, [loadOfflineModels, loadCurrentLocalModel, refreshSettings]);

  const providerMap = useMemo(() => {
    const map: Record<string, PostProcessProvider> = {};
    settings?.post_process_providers?.forEach((p) => {
      map[p.id] = p;
    });
    return map;
  }, [settings?.post_process_providers]);

  const downloadedOfflineModels = useMemo(
    () =>
      offlineModels.filter(
        (m) =>
          m.is_downloaded &&
          !m.id.startsWith("punct-") &&
          m.id !== LANGUAGE_DETECTOR_ID,
      ),
    [offlineModels],
  );

  const punctuationModels = useMemo(
    () =>
      offlineModels
        .filter((m) => m.id.startsWith("punct-"))
        .sort((a, b) => (a.size_mb ?? 0) - (b.size_mb ?? 0)),
    [offlineModels],
  );

  const onlineAsrModels = useMemo(
    () => (settings?.cached_models ?? []).filter((m) => m.model_type === "asr"),
    [settings?.cached_models],
  );

  const isOnlineAsr = settings?.online_asr_enabled ?? false;
  const punctuationEnabled = settings?.punctuation_enabled ?? false;
  const selectedPunctuationModelId =
    settings?.punctuation_model ?? DEFAULT_PUNCTUATION_MODEL_ID;

  const activeOnlineAsrModel = useMemo(
    () =>
      onlineAsrModels.find(
        (m) => m.id === settings?.selected_asr_model?.primary_id,
      ) ?? null,
    [onlineAsrModels, settings?.selected_asr_model?.primary_id],
  );

  const activeOfflineAsrModel = useMemo(
    () =>
      downloadedOfflineModels.find((m) => m.id === currentLocalModelId) ?? null,
    [downloadedOfflineModels, currentLocalModelId],
  );

  const selectedAsrValue = useMemo(() => {
    if (isOnlineAsr && activeOnlineAsrModel) {
      return `online:${activeOnlineAsrModel.id}`;
    }
    if (!isOnlineAsr && activeOfflineAsrModel) {
      return `local:${activeOfflineAsrModel.id}`;
    }
    return "";
  }, [isOnlineAsr, activeOnlineAsrModel, activeOfflineAsrModel]);

  const asrFallbackCandidates = useMemo(
    () =>
      onlineAsrModels
        .filter((m) => m.id !== settings?.selected_asr_model?.primary_id)
        .map((m) => ({
          id: m.id,
          name: getModelDisplayName(m),
          providerLabel: providerMap[m.provider_id]?.label ?? m.provider_id,
        })),
    [onlineAsrModels, providerMap, settings?.selected_asr_model?.primary_id],
  );

  const handleAsrValueChange = useCallback(
    async (value: string) => {
      if (!value || value === selectedAsrValue) return;
      setIsSwitchingAsr(true);
      try {
        if (value.startsWith("local:")) {
          const modelId = value.slice("local:".length);
          if (settings?.online_asr_enabled) {
            await toggleOnlineAsr(false);
          }
          await invoke("set_active_model", { modelId });
          setCurrentLocalModelId(modelId);
          await refreshSettings();
          const target = downloadedOfflineModels.find((m) => m.id === modelId);
          const name = target ? getTranslatedModelName(target, t) : modelId;
          toast.success(
            t("settings.modelsWorkbench.engines.switchedModel", { name }),
          );
        } else if (value.startsWith("online:")) {
          const modelId = value.slice("online:".length);
          if (!settings?.online_asr_enabled) {
            await toggleOnlineAsr(true);
          }
          await selectAsrModel(modelId);
          const target = onlineAsrModels.find((m) => m.id === modelId);
          const name = target ? getModelDisplayName(target) : modelId;
          toast.success(
            t("settings.modelsWorkbench.engines.switchedModel", { name }),
          );
        }
      } catch (err) {
        toast.error(
          t("settings.modelsWorkbench.engines.switchFailed", {
            error: String(err),
          }),
        );
      } finally {
        setIsSwitchingAsr(false);
      }
    },
    [
      downloadedOfflineModels,
      onlineAsrModels,
      refreshSettings,
      selectAsrModel,
      selectedAsrValue,
      settings?.online_asr_enabled,
      t,
      toggleOnlineAsr,
    ],
  );

  const handlePunctuationModelChange = useCallback(
    async (modelId: string) => {
      if (!modelId || modelId === selectedPunctuationModelId) return;
      await updateSetting("punctuation_model", modelId);
      const model = punctuationModels.find((m) => m.id === modelId);
      if (model && !model.is_downloaded) {
        setIsDownloadingPunctuation(true);
        try {
          await invoke("download_model", { modelId });
          await loadOfflineModels();
        } catch (err) {
          toast.error(err instanceof Error ? err.message : String(err));
        } finally {
          setIsDownloadingPunctuation(false);
        }
      }
    },
    [
      loadOfflineModels,
      punctuationModels,
      selectedPunctuationModelId,
      updateSetting,
    ],
  );

  const hasAnyAsrOption =
    downloadedOfflineModels.length > 0 || onlineAsrModels.length > 0;

  return (
    <Card shadow="sm" className="px-4 py-3 border border-(--gray-a4)">
      <Flex
        align="center"
        justify="between"
        gap="3"
        wrap="wrap"
        className="min-h-[30px]"
      >
        {/* Left: Active ASR Model label + Source badge + Unified grouped selector */}
        <Flex align="center" gap="2" wrap="wrap" className="min-w-0 flex-1">
          <Flex align="center" gap="2" className="shrink-0">
            <IconMicrophone
              size={16}
              className="text-[var(--accent-10)] shrink-0"
            />
            <Text
              size="2"
              weight="medium"
              className="text-(--gray-12) whitespace-nowrap"
            >
              {t(
                "settings.modelsWorkbench.engines.activeModelLabel",
                "Active Model",
              )}
            </Text>
            <Badge
              size="1"
              variant="soft"
              color={isOnlineAsr ? "blue" : "green"}
              className="shrink-0"
            >
              {isOnlineAsr
                ? t("settings.modelsWorkbench.engines.onlineBadge", "Cloud API")
                : t(
                    "settings.modelsWorkbench.engines.localBadge",
                    "Local Offline",
                  )}
            </Badge>
          </Flex>

          <Select.Root
            size="2"
            value={selectedAsrValue}
            onValueChange={(v) => void handleAsrValueChange(v)}
            disabled={isSwitchingAsr || !hasAnyAsrOption}
          >
            <Select.Trigger
              variant="surface"
              className="min-w-[220px] max-w-[300px]"
              placeholder={
                hasAnyAsrOption
                  ? t(
                      "settings.modelsWorkbench.engines.asrSelectorPlaceholder",
                      "Select speech recognition model",
                    )
                  : !isOnlineAsr && downloadedOfflineModels.length === 0
                    ? t(
                        "settings.modelsWorkbench.engines.noDownloadedOffline",
                        "No downloaded offline models",
                      )
                    : t(
                        "settings.modelsWorkbench.engines.noModelSelected",
                        "No model selected",
                      )
              }
            />
            <Select.Content position="popper" style={{ maxHeight: 320 }}>
              {downloadedOfflineModels.length > 0 && (
                <Select.Group>
                  <Select.Label>
                    {t(
                      "settings.modelsWorkbench.engines.offlineGroupLabel",
                      "Local Offline Models",
                    )}
                  </Select.Label>
                  {downloadedOfflineModels.map((model) => (
                    <Select.Item
                      key={`local:${model.id}`}
                      value={`local:${model.id}`}
                    >
                      {getTranslatedModelName(model, t)}
                    </Select.Item>
                  ))}
                </Select.Group>
              )}

              {downloadedOfflineModels.length > 0 &&
                onlineAsrModels.length > 0 && <Select.Separator />}

              {onlineAsrModels.length > 0 && (
                <Select.Group>
                  <Select.Label>
                    {t(
                      "settings.modelsWorkbench.engines.onlineGroupLabel",
                      "Cloud API Models",
                    )}
                  </Select.Label>
                  {onlineAsrModels.map((model) => {
                    const providerLabel =
                      providerMap[model.provider_id]?.label ??
                      model.provider_id;
                    return (
                      <Select.Item
                        key={`online:${model.id}`}
                        value={`online:${model.id}`}
                      >
                        {`${getModelDisplayName(model)} · ${providerLabel}`}
                      </Select.Item>
                    );
                  })}
                </Select.Group>
              )}
            </Select.Content>
          </Select.Root>
        </Flex>

        {/* Right: Cloud ASR Fallback + Vertical Divider + Auto Punctuation */}
        <Flex align="center" gap="3" wrap="wrap" className="shrink-0">
          {isOnlineAsr &&
            settings?.selected_asr_model &&
            onlineAsrModels.length >= 2 && (
              <>
                <Flex align="center" gap="2">
                  <Text size="1" color="gray" className="whitespace-nowrap">
                    {t(
                      "settings.modelsWorkbench.engines.fallbackLabel",
                      "Fallback",
                    )}
                  </Text>
                  <AsrFallbackSelector
                    chain={settings.selected_asr_model}
                    onUpdate={(chain) =>
                      void updateModelChain("selected_asr_model", chain)
                    }
                    asrModels={asrFallbackCandidates}
                  />
                </Flex>
                <Separator orientation="vertical" size="1" />
              </>
            )}

          <Flex align="center" gap="2">
            <Switch
              size="1"
              checked={punctuationEnabled}
              disabled={isUpdating("punctuation_enabled")}
              onCheckedChange={(checked) =>
                void updateSetting("punctuation_enabled", checked)
              }
            />
            <Text size="2" color="gray" className="whitespace-nowrap">
              {t("settings.advanced.punctuation.label")}
            </Text>

            {punctuationEnabled && punctuationModels.length > 0 && (
              <Select.Root
                size="1"
                value={selectedPunctuationModelId}
                onValueChange={(v) => void handlePunctuationModelChange(v)}
                disabled={
                  isDownloadingPunctuation || isUpdating("punctuation_model")
                }
              >
                <Select.Trigger
                  variant="soft"
                  color="gray"
                  className="max-w-[190px]"
                  aria-label={t("settings.asrModels.pipeline.punctuationModel")}
                />
                <Select.Content position="popper">
                  {punctuationModels.map((model) => (
                    <Select.Item key={model.id} value={model.id}>
                      {`${getTranslatedModelName(model, t)} · ${model.size_mb} MB`}
                    </Select.Item>
                  ))}
                </Select.Content>
              </Select.Root>
            )}
          </Flex>
        </Flex>
      </Flex>
    </Card>
  );
};

export const ActiveEnginesOverview = AsrActiveEngineBar;
