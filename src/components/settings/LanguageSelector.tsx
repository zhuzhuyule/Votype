import React, { useEffect, useMemo, useState } from "react";
import { Badge, Button, Flex, Text } from "@radix-ui/themes";
import { IconDownload, IconInfoCircle, IconLoader2 } from "@tabler/icons-react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useTranslation } from "react-i18next";
import { useSettings } from "../../hooks/useSettings";
import { useModels } from "../../hooks/useModels";
import {
  LANGUAGE_DETECTOR_SIZE,
  useLanguageDetector,
} from "../../hooks/useLanguageDetector";
import { LANGUAGES } from "../../lib/constants/languages";
import type { LanguageStatus, ModelInfo } from "../../lib/types";
import { ActionWrapper } from "../ui";
import { Dropdown, DropdownOption } from "../ui/Dropdown";
import { SettingContainer } from "../ui/SettingContainer";

interface LanguageSelectorProps {
  descriptionMode?: "inline" | "tooltip";
  grouped?: boolean;
}

const getLanguageDisplayName = (code: string): string =>
  LANGUAGES.find((l) => l.value === code)?.label ?? code;

export const LanguageSelector: React.FC<LanguageSelectorProps> = ({
  descriptionMode = "tooltip",
  grouped = false,
}) => {
  const { t } = useTranslation();
  const { getSetting, updateSetting, resetSetting, isUpdating } = useSettings();
  const { currentModel, loadCurrentModel, models } = useModels();
  const detector = useLanguageDetector();

  const selectedLanguage = getSetting("selected_language") || "auto";
  const spokenLanguages = getSetting("spoken_languages");
  const languageDetection = getSetting("language_detection");
  const currentModelInfo = models.find((m: ModelInfo) => m.id === currentModel);

  const [languageStatus, setLanguageStatus] = useState<LanguageStatus | null>(
    null,
  );

  useEffect(() => {
    const modelStateUnlisten = listen("model-state-changed", () => {
      loadCurrentModel();
    });

    return () => {
      modelStateUnlisten.then((fn) => fn());
    };
  }, [loadCurrentModel]);

  useEffect(() => {
    if (!currentModel) {
      setLanguageStatus(null);
      return;
    }
    let cancelled = false;
    invoke<LanguageStatus>("get_language_status", { modelId: currentModel })
      .then((status) => {
        if (!cancelled) setLanguageStatus(status);
      })
      .catch((err) => {
        console.error("Failed to fetch language status:", err);
      });
    return () => {
      cancelled = true;
    };
  }, [
    currentModel,
    selectedLanguage,
    spokenLanguages,
    languageDetection,
    detector.downloaded,
  ]);

  const supportStatus = (() => {
    if (!currentModel) return "noModel";
    if (!currentModelInfo) return "unknownModel";
    const supported = currentModelInfo.supported_languages ?? [];
    if (supported.length === 1) return "unsupportedModel";
    const modelId = currentModelInfo.id.toLowerCase();
    if (modelId.includes("sensevoice") || modelId.includes("sense-voice")) {
      return "sensevoice";
    }
    if (supported.length > 1 || modelId.includes("whisper")) {
      return "whisper";
    }
    return "unsupportedEngine";
  })() as
    | "noModel"
    | "unknownModel"
    | "unsupportedModel"
    | "whisper"
    | "sensevoice"
    | "unsupportedEngine";

  const isDisabled =
    supportStatus === "noModel" ||
    supportStatus === "unknownModel" ||
    supportStatus === "unsupportedModel" ||
    supportStatus === "unsupportedEngine";

  const languageOptions: DropdownOption[] = useMemo(() => {
    const supported = currentModelInfo?.supported_languages ?? [];
    if (supported.length === 0) {
      return LANGUAGES.map((lang) => ({
        value: lang.value,
        label: lang.label,
      }));
    }
    const baseSet = new Set(
      supported.map((code) => code.split(/[-_]/)[0].toLowerCase()),
    );
    return LANGUAGES.filter((lang) => {
      if (lang.value === "auto") return true;
      const base = lang.value.split(/[-_]/)[0].toLowerCase();
      return (
        supported.includes(lang.value) ||
        supported.includes(base) ||
        baseSet.has(base)
      );
    }).map((lang) => ({
      value: lang.value,
      label: lang.label,
    }));
  }, [currentModelInfo]);

  const handleLanguageChange = async (value: string) => {
    await updateSetting("selected_language", value);
  };

  const handleReset = async () => {
    await resetSetting("selected_language");
  };

  const descriptionMap: Record<typeof supportStatus, string> = {
    noModel: t("settings.general.language.descriptionNoModel"),
    unknownModel: t("settings.general.language.descriptionUnknownModel"),
    unsupportedModel: t("settings.general.language.descriptionUnsupported"),
    unsupportedEngine: t(
      "settings.general.language.descriptionUnsupportedEngine",
    ),
    whisper: t("settings.general.language.description"),
    sensevoice: t("settings.general.language.descriptionSenseVoice"),
  };

  const statusNote = useMemo(() => {
    if (!languageStatus) return null;
    if (languageStatus.kind === "detector_missing") {
      return t("settings.general.language.detectorMissingNote", {
        fallback: getLanguageDisplayName(languageStatus.fallback),
      });
    }
    if (languageStatus.kind === "auto_unavailable") {
      const lang = getLanguageDisplayName(languageStatus.language);
      if (languageStatus.reason.kind === "one_language") {
        return t("settings.general.language.autoUnavailable.oneLanguage", {
          language: lang,
        });
      }
      if (languageStatus.reason.kind === "no_match") {
        return t("settings.general.language.autoUnavailable.noMatch", {
          language: lang,
        });
      }
      if (languageStatus.reason.kind === "undetectable") {
        return t("settings.general.language.autoUnavailable.undetectable", {
          languages: languageStatus.reason.languages
            .map(getLanguageDisplayName)
            .join(", "),
          language: lang,
        });
      }
    }
    return null;
  }, [languageStatus, t]);

  return (
    <SettingContainer
      title={t("settings.general.language.title")}
      description={descriptionMap[supportStatus]}
      descriptionMode={descriptionMode}
      grouped={grouped}
      disabled={isDisabled}
    >
      <Flex direction="column" align="end" gap="2">
        <Flex align="center" gap="2">
          {languageStatus?.kind === "detector_missing" && (
            <Button
              size="1"
              variant="soft"
              color="blue"
              disabled={detector.downloading}
              onClick={() => detector.download()}
              title={t("settings.general.language.detectorMissingTitle")}
            >
              {detector.downloading ? (
                <>
                  <IconLoader2 size={12} className="animate-spin" />
                  {detector.percent}%
                </>
              ) : (
                <>
                  <IconDownload size={12} />
                  {LANGUAGE_DETECTOR_SIZE}
                </>
              )}
            </Button>
          )}
          <ActionWrapper
            onReset={handleReset}
            resetLabel={t("settings.general.language.title")}
            resetProps={{
              disabled: isUpdating("selected_language") || isDisabled,
            }}
          >
            <Dropdown
              selectedValue={selectedLanguage}
              onSelect={handleLanguageChange}
              options={languageOptions}
              placeholder={t("settings.general.language.searchPlaceholder")}
              disabled={isDisabled || isUpdating("selected_language")}
            />
          </ActionWrapper>
        </Flex>
        {statusNote && (
          <Badge size="1" variant="soft" color="amber">
            <Flex align="center" gap="1">
              <IconInfoCircle size={12} />
              <Text size="1">{statusNote}</Text>
            </Flex>
          </Badge>
        )}
      </Flex>
    </SettingContainer>
  );
};
