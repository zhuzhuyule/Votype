// ASR Models Settings - Main component (refactored)
// This component orchestrates the ASR models settings page using extracted components and hooks

import {
  Badge,
  Box,
  Flex,
  Heading,
  Separator,
  Switch,
  Text,
} from "@radix-ui/themes";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import React, { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { useSettings } from "../../../hooks/useSettings";
import type { ModelInfo } from "../../../lib/types";
import { getTranslatedModelName } from "../../../lib/utils/modelTranslation";
import { Dropdown } from "../../ui/Dropdown";
import { SettingsGroup } from "../../ui/SettingsGroup";
import {
  AddModelDialog,
  ModelFilters,
  ModelGroup,
  ModelSmartRecommendation,
  RemoveModelDialog,
} from "./components";
import { OnlineAsrSection } from "./components/OnlineAsrSection";
import { useAsrModels } from "./hooks/useAsrModels";
import type { AsrModelsSettingsProps } from "./types";

interface ModelStateEvent {
  event_type: string;
  model_id?: string;
}

export type ExtendedAsrModelsSettingsProps = AsrModelsSettingsProps & {
  hideQuickSettings?: boolean;
};

export const AsrModelsSettings: React.FC<ExtendedAsrModelsSettingsProps> = ({
  className,
  hideHeader = false,
  hideQuickSettings = false,
}) => {
  const { t } = useTranslation();
  const { settings, updateSetting, toggleOnlineAsr, refreshSettings } =
    useSettings();
  const [activatingModelId, setActivatingModelId] = useState<string | null>(
    null,
  );

  const {
    // Data
    models,
    groupsByMode,
    favoriteSet,
    punctuationModels,
    punctuationModelOptions,
    selectedPunctuationModelId,

    // UI State
    busy,
    error,
    query,
    statusFilter,
    modeFilter,
    languageFilter,
    typeFilter,
    autoDownloadingPunctuation,

    // Dialog State
    isAddDialogOpen,
    editMode,
    url,
    addName,
    addTags,
    customTagInput,
    removeConfirmOpen,

    // Setters
    setQuery,
    setStatusFilter,
    setModeFilter,
    setLanguageFilter,
    setTypeFilter,
    setIsAddDialogOpen,
    setUrl,
    setAddName,
    setCustomTagInput,

    // Actions
    resetFilters,
    refreshModels,
    openAddDialog,
    openRemoveConfirm,
    confirmRemoveModel,
    addFromUrl,
    toggleAddTag,
    addCustomTag,
    toggleFavorite,
    deleteModelFiles,
    downloadModel,
    openEditDialog,
    setRemoveConfirmOpen,
  } = useAsrModels();

  const handlePunctuationModelSelect = async (modelId: string) => {
    await updateSetting("punctuation_model", modelId);
    const model = punctuationModels.find((m) => m.id === modelId);
    if (model && !model.is_downloaded) {
      await downloadModel(modelId);
    }
  };

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    listen<ModelStateEvent>("model-state-changed", (event) => {
      if (event.payload.event_type === "loading_completed") {
        void refreshSettings();
      }
    }).then((fn) => {
      if (disposed) {
        fn();
      } else {
        unlisten = fn;
      }
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [refreshSettings]);

  const activeLocalModelId = !settings?.online_asr_enabled
    ? (settings?.selected_model ?? null)
    : null;

  const handleActivateLocalModel = useCallback(
    async (model: ModelInfo) => {
      if (
        activatingModelId ||
        model.id.startsWith("punct-") ||
        !model.is_downloaded
      ) {
        return;
      }
      setActivatingModelId(model.id);
      try {
        if (settings?.online_asr_enabled) {
          await toggleOnlineAsr(false);
        }
        await invoke("set_active_model", { modelId: model.id });
        await refreshSettings();
        toast.success(
          `${t("settings.modelsWorkbench.engines.activeBadge", "Active")}: ${getTranslatedModelName(model, t)}`,
        );
      } catch (err) {
        toast.error(err instanceof Error ? err.message : String(err));
      } finally {
        setActivatingModelId(null);
      }
    },
    [
      activatingModelId,
      settings?.online_asr_enabled,
      toggleOnlineAsr,
      refreshSettings,
      t,
    ],
  );

  return (
    <Flex
      direction="column"
      className={`w-full mx-auto ${hideHeader ? "space-y-4" : "space-y-8"} ${className || "max-w-5xl"}`}
    >
      {!hideHeader && (
        <Box mb="4" px="1">
          <Heading
            size="4"
            weight="bold"
            highContrast
            style={{ color: "var(--gray-12)" }}
          >
            {t("settings.asrModels.title")}
          </Heading>
          <Text size="2" color="gray" mt="1" style={{ display: "block" }}>
            {t("settings.asrModels.description")}
          </Text>
        </Box>
      )}

      <Box className={hideHeader ? "space-y-4" : "space-y-8"}>
        {/* Auto-downloading punctuation model notice */}
        {autoDownloadingPunctuation && (
          <Box className="bg-blue-500/10 border border-blue-500/20 rounded-lg p-3">
            <Text size="2" color="blue">
              {t(
                "settings.asrModels.autoDownloadingPunctuation",
                "Auto-downloading punctuation model...",
              )}
            </Text>
          </Box>
        )}

        {/* Cloud ASR Models Section */}
        <OnlineAsrSection />

        {/* Smart Recommendation Card */}
        <ModelSmartRecommendation
          models={models}
          busy={busy}
          onRefresh={refreshModels}
        />

        {/* Quick Settings Group */}
        {!hideQuickSettings && (
          <SettingsGroup title={t("settings.asrModels.quickSettings.title")}>
            <Flex direction="column" gap="4" py="2">
              {/* Punctuation toggle */}
              <Flex justify="between" align="center" gap="3" wrap="wrap">
                <Box>
                  <Text size="2" weight="medium">
                    {t("settings.asrModels.pipeline.punctuation")}
                  </Text>
                  <Text size="1" color="gray" style={{ display: "block" }}>
                    {t("settings.asrModels.pipeline.punctuationHint")}
                  </Text>
                </Box>
                <Switch
                  checked={settings?.punctuation_enabled ?? false}
                  onCheckedChange={(checked) =>
                    updateSetting("punctuation_enabled", checked)
                  }
                />
              </Flex>

              {/* Punctuation model selector */}
              {settings?.punctuation_enabled && (
                <Flex justify="between" align="center" gap="3" wrap="wrap">
                  <Box>
                    <Text size="2" weight="medium">
                      {t("settings.asrModels.pipeline.punctuationModel")}
                    </Text>
                    <Text size="1" color="gray" style={{ display: "block" }}>
                      {t("settings.asrModels.pipeline.punctuationModelHint")}
                    </Text>
                  </Box>
                  <Dropdown
                    options={punctuationModelOptions}
                    selectedValue={selectedPunctuationModelId}
                    onSelect={handlePunctuationModelSelect}
                    disabled={busy || punctuationModelOptions.length === 0}
                    enableFilter={false}
                  />
                </Flex>
              )}
            </Flex>
          </SettingsGroup>
        )}

        {/* Library Group */}
        <SettingsGroup
          title={t(
            "settings.modelsWorkbench.engines.offlineAsrSectionTitle",
            "Offline ASR Models",
          )}
          description={t("settings.asrModels.library.description")}
          actions={
            <Badge variant="soft" color="gray">
              {t("settings.asrModels.library.count", { count: models.length })}
            </Badge>
          }
        >
          <Flex direction="column" gap="4" py="2">
            {/* Error display */}
            {!isAddDialogOpen && error && (
              <Text size="2" color="red">
                {error}
              </Text>
            )}

            {/* Integrated Search, Streamlined Filters and Actions */}
            <ModelFilters
              t={t}
              query={query}
              setQuery={setQuery}
              statusFilter={statusFilter}
              setStatusFilter={setStatusFilter}
              modeFilter={modeFilter}
              setModeFilter={setModeFilter}
              languageFilter={languageFilter}
              setLanguageFilter={setLanguageFilter}
              typeFilter={typeFilter}
              setTypeFilter={setTypeFilter}
              onReset={resetFilters}
              disabled={busy}
              extraActions={
                <AddModelDialog
                  t={t}
                  isOpen={isAddDialogOpen}
                  onOpenChange={setIsAddDialogOpen}
                  editMode={editMode}
                  url={url}
                  setUrl={setUrl}
                  addName={addName}
                  setAddName={setAddName}
                  addTags={addTags}
                  customTagInput={customTagInput}
                  setCustomTagInput={setCustomTagInput}
                  onToggleTag={toggleAddTag}
                  onAddCustomTag={addCustomTag}
                  onOpenAddDialog={openAddDialog}
                  onSubmit={addFromUrl}
                  busy={busy}
                  error={error}
                />
              }
            />

            <Separator size="4" />

            {/* Model groups */}
            <Box className="space-y-5">
              {groupsByMode.map(([mode, list]) => (
                <ModelGroup
                  key={mode}
                  mode={mode}
                  models={list}
                  t={t}
                  favoriteSet={favoriteSet}
                  activeLocalModelId={activeLocalModelId}
                  activatingModelId={activatingModelId}
                  busy={busy || activatingModelId !== null}
                  onSelectActive={handleActivateLocalModel}
                  onToggleFavorite={toggleFavorite}
                  onDownload={downloadModel}
                  onDeleteFiles={deleteModelFiles}
                  onEdit={openEditDialog}
                  onRemove={openRemoveConfirm}
                />
              ))}
            </Box>
          </Flex>
        </SettingsGroup>
      </Box>

      {/* Remove Confirmation Dialog */}
      <RemoveModelDialog
        t={t}
        isOpen={removeConfirmOpen}
        onOpenChange={setRemoveConfirmOpen}
        onConfirm={confirmRemoveModel}
      />
    </Flex>
  );
};
