import { AlertDialog, Badge, Box, Button, Flex, Text } from "@radix-ui/themes";
import {
  IconPlugConnected,
  IconPlus,
  IconSettings,
  IconTrash,
} from "@tabler/icons-react";
import React, { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";

import { useSettings } from "../../../hooks/useSettings";
import {
  DEFAULT_MODEL_LIST_VIEW_STATE,
  hasStoredModelListViewState,
  readModelListViewState,
  sanitizeProviderFilter,
  writeModelListViewState,
} from "../../../lib/modelListViewState";
import type { ModelType, PostProcessProvider } from "../../../lib/types";
import { Card } from "../../ui/Card";
import { usePostProcessProviderState } from "../PostProcessingSettingsApi/usePostProcessProviderState";
import {
  formatProviderEndpoint,
  getProviderProtocolBadge,
  isAcpProviderObject,
  isAppleProviderObject,
  ProviderAvatar,
  ProviderConfigDialog,
  providerHasConfiguredKey,
  ProviderTemplatePickerDialog,
} from "./ApiSettings";
import { AddModelDialog } from "./dialogs/AddModelDialog";
import { ModelListPanel } from "./ModelConfigurationPanel";
import type { ProviderTemplate } from "./providerTemplates";

const LLM_TARGET_TYPES: ModelType[] = ["text", "other"];

function getStoredModelListViewState() {
  if (typeof window === "undefined") {
    return DEFAULT_MODEL_LIST_VIEW_STATE;
  }

  return readModelListViewState(window.localStorage);
}

export const ModelsConfiguration: React.FC = () => {
  const { t } = useTranslation();

  const providerState = usePostProcessProviderState();
  const { settings, addCustomProvider, removeCustomProvider } = useSettings();

  const [isModelPickerOpen, setIsModelPickerOpen] = useState(false);
  const [isTemplatePickerOpen, setIsTemplatePickerOpen] = useState(false);
  const [isConfigDialogOpen, setIsConfigDialogOpen] = useState(false);
  const [deleteTargetProvider, setDeleteTargetProvider] =
    useState<PostProcessProvider | null>(null);
  const [avatarRefreshToken, setAvatarRefreshToken] = useState(0);

  // Provider filter: null = all providers, string = specific provider ID
  const [providerFilter, setProviderFilter] = useState<string | null>(() => {
    if (typeof window !== "undefined") {
      const storage = window.localStorage;
      if (hasStoredModelListViewState(storage)) {
        return readModelListViewState(storage).providerFilter;
      }
    }
    return null;
  });

  const providers = providerState.providers;

  // Sanitize providerFilter when provider list changes (e.g. after deletion)
  useEffect(() => {
    const providerIds = providers.map((provider) => provider.id);
    const sanitizedState = sanitizeProviderFilter(
      {
        ...getStoredModelListViewState(),
        providerFilter,
      },
      providerIds,
    );

    if (sanitizedState.providerFilter !== providerFilter) {
      setProviderFilter(sanitizedState.providerFilter);
    }
  }, [providerFilter, providers]);

  // Keep providerState's viewing provider in sync with active provider filter
  useEffect(() => {
    if (
      providerFilter &&
      providers.some((p) => p.id === providerFilter) &&
      providerState.selectedProviderId !== providerFilter
    ) {
      void providerState.handleProviderSelect(providerFilter);
    }
  }, [
    providerFilter,
    providers,
    providerState.selectedProviderId,
    providerState.handleProviderSelect,
  ]);

  // Close provider-scoped modals if all providers are removed
  useEffect(() => {
    if (providers.length === 0) {
      setIsConfigDialogOpen(false);
      setIsModelPickerOpen(false);
      setDeleteTargetProvider(null);
    }
  }, [providers.length]);

  // Persist providerFilter to localStorage
  useEffect(() => {
    if (typeof window === "undefined") {
      return;
    }

    writeModelListViewState(window.localStorage, {
      ...getStoredModelListViewState(),
      providerFilter,
    });
  }, [providerFilter]);

  const providerMap = useMemo(() => {
    const map: Record<string, PostProcessProvider> = {};
    providers.forEach((p) => {
      map[p.id] = p;
    });
    return map;
  }, [providers]);

  const llmModels = useMemo(() => {
    return (settings?.cached_models ?? []).filter(
      (m) =>
        LLM_TARGET_TYPES.includes(m.model_type) &&
        Boolean(providerMap[m.provider_id]),
    );
  }, [settings?.cached_models, providerMap]);

  const modelCountByProvider = useMemo(() => {
    const counts: Record<string, number> = {};
    for (const model of llmModels) {
      counts[model.provider_id] = (counts[model.provider_id] ?? 0) + 1;
    }
    return counts;
  }, [llmModels]);

  const selectedFilterProvider = useMemo(
    () => (providerFilter ? (providerMap[providerFilter] ?? null) : null),
    [providerFilter, providerMap],
  );

  const selectedProviderModelCount = selectedFilterProvider
    ? (modelCountByProvider[selectedFilterProvider.id] ?? 0)
    : 0;

  const handleSelectProviderPill = useCallback(
    (providerId: string | null) => {
      setProviderFilter(providerId);
      if (providerId) {
        void providerState.handleProviderSelect(providerId);
      }
    },
    [providerState],
  );

  const handleSelectTemplate = useCallback(
    async (template: ProviderTemplate) => {
      const created = await addCustomProvider({
        id: template.id !== "custom" ? template.id : undefined,
        label: template.label,
        baseUrl: template.baseUrl,
        modelsEndpoint: template.modelsEndpoint,
        apiFormat: template.apiFormat,
      });
      setIsTemplatePickerOpen(false);
      setProviderFilter(created.id);
      await providerState.handleProviderSelect(created.id);
      if (!isAppleProviderObject(created)) {
        setIsConfigDialogOpen(true);
      }
    },
    [addCustomProvider, providerState],
  );

  const handleDeleteProvider = useCallback(
    async (providerId: string) => {
      const remaining = providers.filter((p) => p.id !== providerId);
      setDeleteTargetProvider(null);
      setIsConfigDialogOpen(false);
      setIsModelPickerOpen(false);
      await removeCustomProvider(providerId);
      if (remaining.length > 0) {
        const nextId = remaining[0].id;
        setProviderFilter(nextId);
        await providerState.handleProviderSelect(nextId);
      } else {
        setProviderFilter(null);
      }
    },
    [providers, removeCustomProvider, providerState],
  );

  const handleOpenAddModelForSelected = useCallback(async () => {
    if (selectedFilterProvider) {
      if (providerState.selectedProviderId !== selectedFilterProvider.id) {
        await providerState.handleProviderSelect(selectedFilterProvider.id);
      }
      setIsModelPickerOpen(true);
    }
  }, [providerState, selectedFilterProvider]);

  const handleOpenConfigForSelected = useCallback(async () => {
    if (selectedFilterProvider) {
      if (providerState.selectedProviderId !== selectedFilterProvider.id) {
        await providerState.handleProviderSelect(selectedFilterProvider.id);
      }
      setIsConfigDialogOpen(true);
    }
  }, [providerState, selectedFilterProvider]);

  const handleQuickSwitched = useCallback((targetProviderId: string) => {
    setProviderFilter(targetProviderId);
  }, []);

  const avatarOverrides = settings?.post_process_provider_avatar_overrides;

  // Scenario A: No providers added yet -> clean empty-state onboarding card
  if (providers.length === 0) {
    return (
      <Flex direction="column" gap="4" className="max-w-5xl w-full mx-auto">
        <Card className="px-6 py-12">
          <Flex
            direction="column"
            align="center"
            justify="center"
            gap="3"
            className="text-center max-w-md mx-auto"
          >
            <Box className="flex h-12 w-12 items-center justify-center rounded-2xl bg-(--accent-a3) text-(--accent-11)">
              <IconPlugConnected size={24} strokeWidth={1.7} />
            </Box>
            <Text size="4" weight="bold" className="text-(--gray-12)">
              {t(
                "settings.modelsWorkbench.provider.emptyTitle",
                "No Model Providers Yet",
              )}
            </Text>
            <Text size="2" color="gray" className="leading-relaxed">
              {t(
                "settings.modelsWorkbench.provider.emptyDescription",
                "Add a cloud API (OpenAI, Anthropic, DeepSeek, etc.) or a zero-key local ACP CLI to get started.",
              )}
            </Text>
            <Button
              size="2"
              variant="solid"
              onClick={() => setIsTemplatePickerOpen(true)}
              className="mt-2 cursor-pointer"
            >
              <IconPlus size={15} />
              {t("settings.postProcessing.api.providers.add")}
            </Button>
          </Flex>
        </Card>

        <ProviderTemplatePickerDialog
          open={isTemplatePickerOpen}
          onOpenChange={setIsTemplatePickerOpen}
          onSelectTemplate={handleSelectTemplate}
          avatarRefreshToken={avatarRefreshToken}
        />
      </Flex>
    );
  }

  // Scenario B: >=1 providers -> unified pill filter bar + context strip + model list
  const selectedProtocolBadge = selectedFilterProvider
    ? getProviderProtocolBadge(selectedFilterProvider, t)
    : null;
  const selectedEndpointText = selectedFilterProvider
    ? formatProviderEndpoint(
        selectedFilterProvider.base_url,
        t(
          "settings.modelsWorkbench.provider.customEndpointFallback",
          "Custom endpoint",
        ),
      )
    : "";
  const selectedIsAcp = isAcpProviderObject(selectedFilterProvider);
  const selectedIsApple = isAppleProviderObject(selectedFilterProvider);
  const selectedNeedsKeySetup =
    Boolean(selectedFilterProvider) &&
    !selectedIsAcp &&
    !selectedIsApple &&
    !providerHasConfiguredKey(
      selectedFilterProvider!.id,
      providerState.apiKeys,
    );

  return (
    <Flex direction="column" gap="4" className="max-w-5xl w-full mx-auto">
      <Card className="p-4 sm:p-5">
        <Flex direction="column" gap="4">
          {/* Single-row adaptive pill filter bar */}
          <Flex
            wrap="wrap"
            align="center"
            justify="between"
            gap="3"
            className="pb-4 border-b border-(--gray-a4)"
          >
            <Flex wrap="wrap" align="center" gap="2" className="min-w-0 flex-1">
              {/* "All" pill */}
              <button
                type="button"
                onClick={() => handleSelectProviderPill(null)}
                className={`inline-flex h-8 items-center gap-1.5 rounded-full border px-3 text-xs font-medium transition-colors cursor-pointer whitespace-nowrap ${
                  providerFilter === null
                    ? "border-transparent bg-(--accent-9) text-white shadow-xs"
                    : "border-(--gray-a4) bg-(--gray-a2) text-(--gray-11) hover:border-(--gray-a6) hover:bg-(--gray-a3) hover:text-(--gray-12)"
                }`}
              >
                <span>
                  {t("settings.postProcessing.models.filter.all", "All")}
                </span>
                <span
                  className={`tabular-nums text-[11px] ${
                    providerFilter === null
                      ? "text-white/85"
                      : "text-(--gray-9)"
                  }`}
                >
                  {llmModels.length}
                </span>
              </button>

              {/* Added provider pills */}
              {providers.map((provider) => {
                const isSelected = providerFilter === provider.id;
                const count = modelCountByProvider[provider.id] ?? 0;
                return (
                  <button
                    key={provider.id}
                    type="button"
                    onClick={() => handleSelectProviderPill(provider.id)}
                    className={`inline-flex h-8 max-w-[220px] items-center gap-1.5 rounded-full border pl-1.5 pr-2.5 text-xs font-medium transition-colors cursor-pointer ${
                      isSelected
                        ? "border-(--accent-7) bg-(--accent-a3) text-(--accent-11) shadow-xs"
                        : "border-(--gray-a4) bg-white/90 text-(--gray-11) hover:border-(--gray-a6) hover:bg-(--gray-a2) hover:text-(--gray-12)"
                    }`}
                    title={provider.label}
                  >
                    <ProviderAvatar
                      providerId={provider.id}
                      baseUrl={provider.base_url}
                      label={provider.label}
                      compact
                      refreshToken={avatarRefreshToken}
                      overrideValue={avatarOverrides?.[provider.id] ?? null}
                    />
                    <span className="truncate">{provider.label}</span>
                    <span
                      className={`shrink-0 tabular-nums text-[11px] ${
                        isSelected ? "text-(--accent-11)/80" : "text-(--gray-9)"
                      }`}
                    >
                      {count}
                    </span>
                  </button>
                );
              })}
            </Flex>

            <Button
              size="1"
              variant="soft"
              onClick={() => setIsTemplatePickerOpen(true)}
              className="cursor-pointer shrink-0 h-8 rounded-full px-3"
            >
              <IconPlus size={14} />
              {t("settings.postProcessing.api.providers.add")}
            </Button>
          </Flex>

          {/* Compact provider context strip (only when a specific provider pill is selected) */}
          {selectedFilterProvider && selectedProtocolBadge && (
            <Flex
              align="center"
              justify="between"
              gap="3"
              wrap="wrap"
              className="min-h-[46px] rounded-xl border border-(--gray-a4) bg-(--gray-a2)/60 px-4 py-2.5"
            >
              <Flex align="center" gap="2" className="min-w-0 flex-1">
                <ProviderAvatar
                  providerId={selectedFilterProvider.id}
                  baseUrl={selectedFilterProvider.base_url}
                  label={selectedFilterProvider.label}
                  refreshToken={avatarRefreshToken}
                  overrideValue={
                    avatarOverrides?.[selectedFilterProvider.id] ?? null
                  }
                />
                <Text
                  size="2"
                  weight="bold"
                  className="truncate text-(--gray-12)"
                  title={selectedFilterProvider.label}
                >
                  {selectedFilterProvider.label}
                </Text>
                <Badge
                  size="1"
                  variant="soft"
                  color={selectedProtocolBadge.color}
                  radius="full"
                  className="shrink-0"
                >
                  {selectedProtocolBadge.label}
                </Badge>
                {selectedEndpointText && (
                  <Text
                    size="1"
                    color="gray"
                    className="truncate font-mono text-[11px] opacity-80 hidden sm:inline"
                    title={selectedFilterProvider.base_url}
                  >
                    {selectedEndpointText}
                  </Text>
                )}
              </Flex>

              <Flex align="center" gap="2" className="shrink-0">
                <Button
                  size="1"
                  variant="soft"
                  onClick={() => void handleOpenAddModelForSelected()}
                  className="cursor-pointer px-2.5"
                >
                  <IconPlus size={13} />
                  {t("settings.postProcessing.models.selectModel.addButton")}
                </Button>
                <Button
                  size="1"
                  variant="outline"
                  color="gray"
                  onClick={() => void handleOpenConfigForSelected()}
                  className="cursor-pointer px-2.5"
                >
                  <IconSettings size={13} />
                  {t(
                    "settings.modelsWorkbench.provider.configAction",
                    "Configure",
                  )}
                </Button>
                <Button
                  size="1"
                  variant="soft"
                  color="red"
                  onClick={() =>
                    setDeleteTargetProvider(selectedFilterProvider)
                  }
                  className="cursor-pointer px-2.5"
                  title={t("settings.postProcessing.api.provider.deleteAction")}
                >
                  <IconTrash size={13} />
                  {t("common.delete")}
                </Button>
              </Flex>
            </Flex>
          )}

          {/* Model list OR friendly 0-model prompt for selected provider */}
          {selectedFilterProvider && selectedProviderModelCount === 0 ? (
            <Flex
              direction="column"
              align="center"
              justify="center"
              gap="3"
              py="8"
              px="4"
              className="rounded-xl border border-dashed border-(--gray-a5) bg-(--gray-a2)/30 text-center"
            >
              <Text size="2" weight="medium" className="text-(--gray-12)">
                {t(
                  "settings.modelsWorkbench.provider.noModelsTitle",
                  "No models added for this provider",
                )}
              </Text>
              <Text size="1" color="gray" className="max-w-sm leading-relaxed">
                {selectedNeedsKeySetup
                  ? t(
                      "settings.modelsWorkbench.provider.noModelsHintCloud",
                      "Configure your API connection first, then add models from the list or manually.",
                    )
                  : t(
                      "settings.modelsWorkbench.provider.noModelsHintReady",
                      "You can fetch or add models from this provider right away.",
                    )}
              </Text>
              <Flex align="center" gap="2" mt="1" wrap="wrap" justify="center">
                {selectedNeedsKeySetup ? (
                  <>
                    <Button
                      size="2"
                      variant="solid"
                      onClick={() => void handleOpenConfigForSelected()}
                      className="cursor-pointer"
                    >
                      <IconSettings size={14} />
                      {t(
                        "settings.modelsWorkbench.provider.configureAndAdd",
                        "Configure & Add Models",
                      )}
                    </Button>
                    <Button
                      size="2"
                      variant="soft"
                      color="gray"
                      onClick={() => void handleOpenAddModelForSelected()}
                      className="cursor-pointer"
                    >
                      <IconPlus size={14} />
                      {t(
                        "settings.postProcessing.models.selectModel.addButton",
                      )}
                    </Button>
                  </>
                ) : (
                  <>
                    <Button
                      size="2"
                      variant="solid"
                      onClick={() => void handleOpenAddModelForSelected()}
                      className="cursor-pointer"
                    >
                      <IconPlus size={14} />
                      {t(
                        "settings.postProcessing.models.selectModel.addButton",
                      )}
                    </Button>
                    {!selectedIsApple && (
                      <Button
                        size="2"
                        variant="soft"
                        color="gray"
                        onClick={() => void handleOpenConfigForSelected()}
                        className="cursor-pointer"
                      >
                        <IconSettings size={14} />
                        {t(
                          "settings.modelsWorkbench.provider.configAction",
                          "Configure",
                        )}
                      </Button>
                    )}
                  </>
                )}
              </Flex>
            </Flex>
          ) : (
            <ModelListPanel
              targetType={LLM_TARGET_TYPES}
              providerFilter={providerFilter}
              onProviderFilterChange={handleSelectProviderPill}
            />
          )}
        </Flex>
      </Card>

      {/* Template Picker Dialog */}
      <ProviderTemplatePickerDialog
        open={isTemplatePickerOpen}
        onOpenChange={setIsTemplatePickerOpen}
        onSelectTemplate={handleSelectTemplate}
        avatarRefreshToken={avatarRefreshToken}
      />

      {/* Provider Configuration Dialog */}
      <ProviderConfigDialog
        open={isConfigDialogOpen}
        onOpenChange={setIsConfigDialogOpen}
        providerState={providerState}
        isFetchingModels={providerState.isFetchingModels}
        avatarRefreshToken={avatarRefreshToken}
        onAvatarUpdated={() => setAvatarRefreshToken((v) => v + 1)}
        onOpenAddModel={() => setIsModelPickerOpen(true)}
        onProviderQuickSwitched={handleQuickSwitched}
        onDeleteProvider={handleDeleteProvider}
      />

      {/* Add Model Dialog */}
      <AddModelDialog
        open={isModelPickerOpen}
        onOpenChange={setIsModelPickerOpen}
        providerState={providerState}
        isFetchingModels={providerState.isFetchingModels}
      />

      {/* Context-bar Delete Confirmation AlertDialog */}
      <AlertDialog.Root
        open={Boolean(deleteTargetProvider)}
        onOpenChange={(open) => {
          if (!open) setDeleteTargetProvider(null);
        }}
      >
        <AlertDialog.Content maxWidth="440px">
          <AlertDialog.Title>
            {t("settings.postProcessing.api.provider.deleteTitle")}
          </AlertDialog.Title>
          <AlertDialog.Description size="2">
            {t("settings.postProcessing.api.provider.deleteConfirmation", {
              name: deleteTargetProvider?.label ?? "",
            })}
          </AlertDialog.Description>
          <Flex gap="3" mt="4" justify="end">
            <AlertDialog.Cancel>
              <Button variant="soft" color="gray" className="cursor-pointer">
                {t("common.cancel")}
              </Button>
            </AlertDialog.Cancel>
            <AlertDialog.Action>
              <Button
                color="red"
                className="cursor-pointer"
                onClick={() => {
                  if (deleteTargetProvider) {
                    void handleDeleteProvider(deleteTargetProvider.id);
                  }
                }}
              >
                {t("common.delete")}
              </Button>
            </AlertDialog.Action>
          </Flex>
        </AlertDialog.Content>
      </AlertDialog.Root>
    </Flex>
  );
};
