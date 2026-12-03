import {
  Badge,
  Box,
  Button,
  Card,
  Flex,
  Progress,
  Text,
} from "@radix-ui/themes";
import { IconCheck, IconDownload, IconSparkles } from "@tabler/icons-react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import React, { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { useSettings } from "../../../../hooks/useSettings";
import type { DownloadProgress, ModelInfo } from "../../../../lib/types";
import {
  RECOMMENDED_COMBO_ASR_ID,
  RECOMMENDED_COMBO_PUNCT_ID,
} from "../constants";
import {
  getPairedPunctuationModelId,
  getRecommendedVoiceModelForLocale,
} from "../utils";

export interface ModelSmartRecommendationProps {
  models: ModelInfo[];
  busy?: boolean;
  onRefresh?: () => Promise<void>;
  className?: string;
}

export const ModelSmartRecommendation: React.FC<
  ModelSmartRecommendationProps
> = ({ models, busy = false, onRefresh, className }) => {
  const { t, i18n } = useTranslation();
  const { settings, updateSetting } = useSettings();

  const [isProcessing, setIsProcessing] = useState(false);
  const [statusMessage, setStatusMessage] = useState("");
  const [downloadPercentages, setDownloadPercentages] = useState<
    Record<string, number>
  >({});

  const currentLang =
    i18n.language ||
    (typeof navigator !== "undefined" ? navigator.language : "en");
  const isZh = useMemo(() => {
    const l = currentLang.toLowerCase();
    return (
      l.startsWith("zh") ||
      l.includes("yue") ||
      l.startsWith("cmn") ||
      l.includes("chinese")
    );
  }, [currentLang]);

  // Listen to download progress
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    listen<DownloadProgress>("model-download-progress", (event) => {
      const payload = event.payload;
      if (payload && payload.model_id) {
        setDownloadPercentages((prev) => ({
          ...prev,
          [payload.model_id]: Math.min(
            100,
            Math.max(0, Math.round(payload.percentage)),
          ),
        }));
      }
    }).then((fn) => {
      unlisten = fn;
    });

    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  // Determine target ASR model & paired punctuation model
  const targetAsrModel = useMemo(() => {
    const recommended = getRecommendedVoiceModelForLocale(currentLang, models);
    if (recommended) return recommended;
    return (
      models.find(
        (m) =>
          m.id === RECOMMENDED_COMBO_ASR_ID ||
          m.id.toLowerCase().includes("sensevoice") ||
          m.id.toLowerCase().includes("sense-voice"),
      ) ?? null
    );
  }, [currentLang, models]);

  const targetPunctModel = useMemo(() => {
    return (
      models.find((m) => m.id === RECOMMENDED_COMBO_PUNCT_ID) ??
      models.find((m) => m.id.startsWith("punct-")) ??
      null
    );
  }, [models]);

  const isAsrDownloaded = Boolean(targetAsrModel?.is_downloaded);
  const isPunctDownloaded = Boolean(targetPunctModel?.is_downloaded);
  const isAllDownloaded = isAsrDownloaded && isPunctDownloaded;

  const isAsrActive = Boolean(
    targetAsrModel && settings?.selected_model === targetAsrModel.id,
  );
  const isPunctActive = Boolean(
    settings?.punctuation_enabled &&
      settings?.punctuation_model ===
        (targetPunctModel?.id || RECOMMENDED_COMBO_PUNCT_ID),
  );
  const isFullyActive = isAsrActive && isPunctActive;

  // Active progress percentage if currently downloading
  const activeProgress = useMemo(() => {
    if (!targetAsrModel && !targetPunctModel) return null;
    const asrProg = targetAsrModel
      ? downloadPercentages[targetAsrModel.id]
      : undefined;
    const punctProg = targetPunctModel
      ? downloadPercentages[targetPunctModel.id]
      : undefined;
    if (asrProg !== undefined && asrProg < 100) return asrProg;
    if (punctProg !== undefined && punctProg < 100) return punctProg;
    return null;
  }, [downloadPercentages, targetAsrModel, targetPunctModel]);

  const asrSize = targetAsrModel?.size_mb ?? 241;
  const punctSize = targetPunctModel?.size_mb ?? 62;
  const totalSize = asrSize + punctSize;

  const handleOneClick = useCallback(async () => {
    if (isProcessing || busy) return;
    setIsProcessing(true);
    setStatusMessage("");

    try {
      const asrId = targetAsrModel?.id || RECOMMENDED_COMBO_ASR_ID;
      const punctId = targetPunctModel?.id || RECOMMENDED_COMBO_PUNCT_ID;

      // 1. Download ASR model if needed
      if (!isAsrDownloaded) {
        setStatusMessage(t("settings.asrModels.smartRecommend.downloadingAsr"));
        await invoke("download_model", { modelId: asrId });
        await onRefresh?.();
      }

      // 2. Download Punctuation model if needed
      if (!isPunctDownloaded) {
        setStatusMessage(
          t("settings.asrModels.smartRecommend.downloadingPunct"),
        );
        await invoke("download_model", { modelId: punctId });
        await onRefresh?.();
      }

      // 3. Configure punctuation setting
      setStatusMessage(t("settings.asrModels.smartRecommend.activating"));
      await updateSetting("punctuation_model", punctId);
      await updateSetting("punctuation_enabled", true);

      // 4. Set active ASR model
      await invoke("set_active_model", { modelId: asrId });
      await onRefresh?.();

      toast.success(t("settings.asrModels.smartRecommend.activeBadge"));
    } catch (err: any) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setIsProcessing(false);
      setStatusMessage("");
    }
  }, [
    isProcessing,
    busy,
    targetAsrModel,
    targetPunctModel,
    isAsrDownloaded,
    isPunctDownloaded,
    t,
    onRefresh,
    updateSetting,
  ]);

  return (
    <Card
      className={`overflow-hidden border border-blue-500/25 bg-gradient-to-br from-blue-500/5 via-purple-500/5 to-transparent dark:from-blue-950/20 dark:via-purple-950/20 dark:to-transparent ${className ?? ""}`}
    >
      <Flex direction="column" gap="3" p="3">
        {/* Header row */}
        <Flex justify="between" align="center" wrap="wrap" gap="2">
          <Flex align="center" gap="2">
            <Flex
              align="center"
              justify="center"
              className="w-7 h-7 rounded-lg bg-blue-500/10 text-blue-500"
            >
              <IconSparkles size={16} />
            </Flex>
            <Box>
              <Flex align="center" gap="2">
                <Text size="2" weight="bold">
                  {t("settings.asrModels.smartRecommend.title")}
                </Text>
                <Badge size="1" color={isZh ? "blue" : "purple"} variant="soft">
                  {isZh
                    ? t("settings.asrModels.smartRecommend.tailoredForZh")
                    : t("settings.asrModels.smartRecommend.tailoredForGeneral")}
                </Badge>
              </Flex>
            </Box>
          </Flex>

          {/* Right badge */}
          {isFullyActive ? (
            <Badge size="2" color="green" variant="surface">
              <IconCheck size={12} />
              {t("settings.asrModels.smartRecommend.activeBadge")}
            </Badge>
          ) : isAllDownloaded ? (
            <Badge size="2" color="gray" variant="soft">
              {t("settings.asrModels.smartRecommend.readyBadge")}
            </Badge>
          ) : (
            <Badge size="2" color="amber" variant="soft">
              {t("settings.asrModels.smartRecommend.notDownloaded")}
            </Badge>
          )}
        </Flex>

        {/* Description */}
        <Text size="2" color="gray" className="leading-relaxed">
          {t("settings.asrModels.smartRecommend.description")}
        </Text>

        {/* Model cards grid */}
        <Flex gap="2" align="center" wrap="wrap">
          {/* ASR Model Box */}
          <Box className="flex-1 min-w-[200px] p-2.5 rounded-lg border border-[var(--gray-4)] bg-[var(--color-background)]/60">
            <Flex justify="between" align="start">
              <Box>
                <Text size="1" color="gray" weight="medium">
                  {t("settings.asrModels.smartRecommend.asrRole")}
                </Text>
                <Text size="2" weight="bold" className="block">
                  {targetAsrModel?.name ||
                    t("settings.asrModels.smartRecommend.asrName")}
                </Text>
              </Box>
              <Badge
                size="1"
                color={
                  isAsrActive ? "green" : isAsrDownloaded ? "blue" : "gray"
                }
                variant="soft"
              >
                {isAsrActive
                  ? t("settings.asrModels.smartRecommend.statusActive")
                  : isAsrDownloaded
                    ? t("settings.asrModels.smartRecommend.readyBadge")
                    : `${asrSize} MB`}
              </Badge>
            </Flex>
            <Text
              size="1"
              color="gray"
              className="opacity-75 block mt-1 line-clamp-1"
            >
              {t("settings.asrModels.smartRecommend.asrDesc")}
            </Text>
          </Box>

          <Text size="3" color="gray" weight="bold" className="opacity-50 px-1">
            +
          </Text>

          {/* Punctuation Model Box */}
          <Box className="flex-1 min-w-[200px] p-2.5 rounded-lg border border-[var(--gray-4)] bg-[var(--color-background)]/60">
            <Flex justify="between" align="start">
              <Box>
                <Text size="1" color="gray" weight="medium">
                  {t("settings.asrModels.smartRecommend.punctRole")}
                </Text>
                <Text size="2" weight="bold" className="block">
                  {targetPunctModel?.name ||
                    t("settings.asrModels.smartRecommend.punctName")}
                </Text>
              </Box>
              <Badge
                size="1"
                color={
                  isPunctActive ? "green" : isPunctDownloaded ? "blue" : "gray"
                }
                variant="soft"
              >
                {isPunctActive
                  ? t("settings.asrModels.smartRecommend.statusActive")
                  : isPunctDownloaded
                    ? t("settings.asrModels.smartRecommend.readyBadge")
                    : `${punctSize} MB`}
              </Badge>
            </Flex>
            <Text
              size="1"
              color="gray"
              className="opacity-75 block mt-1 line-clamp-1"
            >
              {t("settings.asrModels.smartRecommend.punctDesc")}
            </Text>
          </Box>
        </Flex>

        {/* Progress indicator during download */}
        {(isProcessing || activeProgress !== null) && (
          <Flex direction="column" gap="1" pt="1">
            <Flex justify="between" align="center">
              <Text size="1" color="blue" weight="medium">
                {statusMessage ||
                  t("settings.asrModels.smartRecommend.downloadingAsr")}
              </Text>
              {activeProgress !== null && (
                <Text size="1" color="gray">
                  {activeProgress}%
                </Text>
              )}
            </Flex>
            <Progress value={activeProgress ?? undefined} size="1" />
          </Flex>
        )}

        {/* Footer actions row */}
        <Flex justify="between" align="center" pt="1" wrap="wrap" gap="2">
          <Text size="1" color="gray">
            {t("settings.asrModels.smartRecommend.totalSize", {
              size: totalSize,
            })}
          </Text>

          <Flex gap="2" align="center">
            {isFullyActive ? (
              <Badge color="green" size="2" variant="soft">
                <IconCheck size={14} />
                {t("settings.asrModels.smartRecommend.activeBadge")}
              </Badge>
            ) : isAllDownloaded ? (
              <Button
                size="2"
                variant="solid"
                color="blue"
                onClick={handleOneClick}
                disabled={isProcessing || busy}
              >
                <IconSparkles size={14} />
                {t("settings.asrModels.smartRecommend.oneClickActivate")}
              </Button>
            ) : (
              <Button
                size="2"
                variant="solid"
                color="blue"
                onClick={handleOneClick}
                disabled={isProcessing || busy}
              >
                <IconDownload size={14} />
                {t(
                  "settings.asrModels.smartRecommend.oneClickDownloadAndActivate",
                )}
              </Button>
            )}
          </Flex>
        </Flex>
      </Flex>
    </Card>
  );
};
