import {
  AlertDialog,
  Badge,
  Box,
  Button,
  Flex,
  Heading,
  IconButton,
  Text,
  Tooltip,
} from "@radix-ui/themes";
import {
  IconCheck,
  IconCloud,
  IconEdit,
  IconPlayerPlay,
  IconPlus,
  IconTrash,
} from "@tabler/icons-react";
import { invoke } from "@tauri-apps/api/core";
import React, { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { useSettings } from "../../../../hooks/useSettings";
import { getModelDisplayName } from "../../../../lib/modelDisplay";
import type { CachedModel } from "../../../../lib/types";
import { Card } from "../../../ui/Card";
import { SettingsGroup } from "../../../ui/SettingsGroup";
import { EditModelDialog } from "../../post-processing/dialogs/EditModelDialog";

export const OnlineAsrSection: React.FC = () => {
  const { t } = useTranslation();
  const {
    settings,
    toggleOnlineAsr,
    selectAsrModel,
    removeCachedModel,
    refreshSettings,
  } = useSettings();
  const [activatingId, setActivatingId] = useState<string | null>(null);
  const [testingId, setTestingId] = useState<string | null>(null);
  const [removingId, setRemovingId] = useState<string | null>(null);
  const [editingModel, setEditingModel] = useState<CachedModel | null>(null);

  const providerNameMap = useMemo(() => {
    const map: Record<string, string> = {};
    for (const provider of settings?.post_process_providers ?? []) {
      map[provider.id] = provider.label;
    }
    return map;
  }, [settings?.post_process_providers]);

  const onlineAsrModels = useMemo(
    () =>
      (settings?.cached_models ?? []).filter(
        (model) => model.model_type === "asr",
      ),
    [settings?.cached_models],
  );

  const activeOnlineAsrId = settings?.online_asr_enabled
    ? (settings?.selected_asr_model?.primary_id ?? null)
    : null;

  const handleAddOnlineAsr = () => {
    window.dispatchEvent(
      new CustomEvent("votype:navigate-models-tab", { detail: "llm" }),
    );
  };

  const handleActivate = async (model: CachedModel) => {
    if (activatingId) return;
    setActivatingId(model.id);
    try {
      if (!settings?.online_asr_enabled) {
        await toggleOnlineAsr(true);
      }
      await selectAsrModel(model.id);
      toast.success(
        `${t("settings.modelsWorkbench.engines.activeBadge", "Active")}: ${getModelDisplayName(model)}`,
      );
    } catch (error) {
      toast.error(error instanceof Error ? error.message : String(error));
    } finally {
      setActivatingId(null);
    }
  };

  const handleTestInference = async (model: CachedModel) => {
    if (testingId) return;
    setTestingId(model.id);
    const toastId = toast.loading(
      t(
        "settings.postProcessing.api.providers.api.testing",
        "Testing connection...",
      ),
    );
    try {
      const result = await invoke<string>("test_asr_model_inference", {
        modelId: model.model_id,
        providerId: model.provider_id,
      });
      const cleaned = (result || "")
        .replace(/<think>[\s\S]*?<\/think>/g, "")
        .trim();
      toast.dismiss(toastId);
      const modelLabel = getModelDisplayName(model);
      const msg = t("settings.postProcessing.api.providers.api.testSuccess", {
        result: cleaned,
      });
      toast.success(`${msg} (${modelLabel})`, {
        duration: 5000,
        closeButton: true,
      });
    } catch (error) {
      toast.dismiss(toastId);
      const errorMessage =
        error instanceof Error ? error.message : String(error);
      toast.error(
        t("settings.postProcessing.api.providers.testFailed", {
          error: errorMessage,
        }),
        {
          duration: Infinity,
          closeButton: true,
          style: { color: "red" },
        },
      );
    } finally {
      setTestingId(null);
    }
  };

  const handleRemove = async (model: CachedModel) => {
    if (removingId) return;
    setRemovingId(model.id);
    try {
      await removeCachedModel(model.id);
    } catch (error) {
      toast.error(error instanceof Error ? error.message : String(error));
    } finally {
      setRemovingId(null);
    }
  };

  return (
    <>
      <SettingsGroup
        title={t(
          "settings.modelsWorkbench.engines.onlineAsrSectionTitle",
          "Cloud ASR Models",
        )}
        description={t(
          "settings.modelsWorkbench.engines.onlineAsrSectionHint",
          "Online speech recognition models configured in your providers.",
        )}
        actions={
          <Flex align="center" gap="2">
            {onlineAsrModels.length > 0 && (
              <Badge variant="soft" color="gray">
                {t("settings.asrModels.library.count", {
                  count: onlineAsrModels.length,
                })}
              </Badge>
            )}
            <Button size="2" variant="soft" onClick={handleAddOnlineAsr}>
              <IconPlus className="w-3.5 h-3.5" />
              {t(
                "settings.modelsWorkbench.engines.addOnlineAsr",
                "Add Online ASR",
              )}
            </Button>
          </Flex>
        }
      >
        {onlineAsrModels.length === 0 ? (
          <Box className="rounded-lg border border-dashed border-[var(--gray-a6)] bg-[var(--gray-a2)] px-4 py-3">
            <Text size="2" color="gray">
              {t(
                "settings.modelsWorkbench.engines.noModelSelected",
                "No model selected",
              )}
            </Text>
          </Box>
        ) : (
          <Box className="space-y-2 py-1">
            {onlineAsrModels.map((model) => {
              const displayName = getModelDisplayName(model);
              const providerLabel =
                providerNameMap[model.provider_id] ?? model.provider_id;
              const isActive = activeOnlineAsrId === model.id;
              const isActivating = activatingId === model.id;
              const isTesting = testingId === model.id;
              const isRemoving = removingId === model.id;

              return (
                <Card
                  key={model.id}
                  className={
                    isActive
                      ? "p-3 border border-emerald-500/50 bg-emerald-500/[0.04]"
                      : "p-3 border border-transparent"
                  }
                >
                  <Flex justify="between" align="center" gap="3">
                    <Box className="min-w-0 flex-1 space-y-1">
                      {/* Line 1: Model Name + Cloud API Badge + Active Badge */}
                      <Flex
                        align="center"
                        gap="2"
                        wrap="wrap"
                        className="min-w-0"
                      >
                        <Heading
                          as="h3"
                          size="3"
                          weight="medium"
                          className="text-gray-900 dark:text-gray-100 truncate"
                        >
                          {displayName}
                        </Heading>
                        <Badge variant="soft" color="blue" size="1">
                          <IconCloud className="w-3 h-3" />
                          {t(
                            "settings.modelsWorkbench.engines.onlineBadge",
                            "Cloud API",
                          )}
                        </Badge>
                        {isActive && (
                          <Badge variant="soft" color="green" size="1">
                            <IconCheck className="w-3 h-3" />
                            {t(
                              "settings.modelsWorkbench.engines.activeBadge",
                              "Active",
                            )}
                          </Badge>
                        )}
                      </Flex>

                      {/* Line 2: Provider label + raw model_id if different */}
                      <Flex
                        align="center"
                        gap="2"
                        wrap="wrap"
                        className="min-w-0"
                      >
                        <Badge variant="soft" color="gray" size="1">
                          {providerLabel}
                        </Badge>
                        {displayName !== model.model_id && (
                          <Text
                            size="1"
                            className="text-gray-400 dark:text-gray-500 font-mono truncate"
                          >
                            {model.model_id}
                          </Text>
                        )}
                      </Flex>
                    </Box>

                    {/* Right actions: Set Active + Test Inference + Edit + Delete */}
                    <Flex gap="2" align="center" className="flex-shrink-0">
                      {!isActive && (
                        <Button
                          size="1"
                          variant="soft"
                          color="blue"
                          onClick={() => handleActivate(model)}
                          disabled={
                            activatingId !== null || removingId !== null
                          }
                          loading={isActivating}
                        >
                          {t(
                            "settings.modelsWorkbench.engines.setActive",
                            "Set Active",
                          )}
                        </Button>
                      )}

                      <Tooltip
                        content={t(
                          "settings.postProcessing.api.providers.testConnection",
                          "Test Connection",
                        )}
                      >
                        <IconButton
                          size="2"
                          variant="soft"
                          color="green"
                          onClick={() => handleTestInference(model)}
                          disabled={testingId !== null || removingId !== null}
                          loading={isTesting}
                        >
                          <IconPlayerPlay className="w-4 h-4" />
                        </IconButton>
                      </Tooltip>

                      <Tooltip content={t("common.edit", "Edit")}>
                        <IconButton
                          size="2"
                          variant="soft"
                          color="gray"
                          onClick={() => setEditingModel(model)}
                          disabled={removingId !== null}
                          aria-label={t("common.edit", "Edit")}
                        >
                          <IconEdit className="w-4 h-4" />
                        </IconButton>
                      </Tooltip>

                      <AlertDialog.Root>
                        <AlertDialog.Trigger>
                          <IconButton
                            size="2"
                            variant="soft"
                            color="red"
                            disabled={removingId !== null}
                            loading={isRemoving}
                            title={t("common.delete", "Delete")}
                            aria-label={t("common.delete", "Delete")}
                          >
                            <IconTrash className="w-4 h-4" />
                          </IconButton>
                        </AlertDialog.Trigger>
                        <AlertDialog.Content maxWidth="450px">
                          <AlertDialog.Title>
                            {t(
                              "settings.postProcessing.models.deleteConfirm.title",
                            )}
                          </AlertDialog.Title>
                          <AlertDialog.Description size="2">
                            {t(
                              "settings.postProcessing.models.deleteConfirm.description",
                            )}
                          </AlertDialog.Description>
                          <Flex gap="3" mt="4" justify="end">
                            <AlertDialog.Cancel>
                              <Button variant="soft" color="gray">
                                {t("common.cancel", "Cancel")}
                              </Button>
                            </AlertDialog.Cancel>
                            <AlertDialog.Action>
                              <Button
                                variant="solid"
                                color="red"
                                onClick={() => void handleRemove(model)}
                              >
                                {t("common.delete", "Delete")}
                              </Button>
                            </AlertDialog.Action>
                          </Flex>
                        </AlertDialog.Content>
                      </AlertDialog.Root>
                    </Flex>
                  </Flex>
                </Card>
              );
            })}
          </Box>
        )}
      </SettingsGroup>

      {editingModel && (
        <EditModelDialog
          model={editingModel}
          onClose={() => setEditingModel(null)}
          onSave={refreshSettings}
        />
      )}
    </>
  );
};
