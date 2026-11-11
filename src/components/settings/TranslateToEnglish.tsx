import React, { useEffect, useMemo } from "react";
import { useTranslation } from "react-i18next";
import { listen } from "@tauri-apps/api/event";
import { ToggleSwitch } from "../ui/ToggleSwitch";
import { useSettings } from "../../hooks/useSettings";
import { useModels } from "../../hooks/useModels";

interface TranslateToEnglishProps {
  descriptionMode?: "inline" | "tooltip";
  grouped?: boolean;
}

export const TranslateToEnglish: React.FC<TranslateToEnglishProps> = React.memo(
  ({ descriptionMode = "tooltip", grouped = false }) => {
    const { t } = useTranslation();
    const { getSetting, updateSetting, isUpdating } = useSettings();
    const { currentModel, loadCurrentModel, models } = useModels();

    const translateToEnglish = getSetting("translate_to_english") || false;
    const currentModelInfo = models.find((model) => model.id === currentModel);
    // Catalog models expose `supports_translation` from schema v2 capabilities.
    // Custom URL models fall back to matching Whisper IDs (excluding turbo).
    const supportsTranslation = currentModelInfo
      ? currentModelInfo.supports_translation ||
        (!currentModelInfo.is_default &&
          currentModelInfo.id.toLowerCase().includes("whisper") &&
          !currentModelInfo.id.toLowerCase().includes("turbo"))
      : false;
    const isDisabledTranslation = !currentModel || !supportsTranslation;

    const description = useMemo(() => {
      if (!currentModel) {
        return t("settings.advanced.translateToEnglish.descriptionNoModel");
      }

      if (!currentModelInfo) {
        return t(
          "settings.advanced.translateToEnglish.descriptionUnknownModel",
        );
      }

      if (!supportsTranslation) {
        const key = currentModelInfo.id.toLowerCase().includes("whisper")
          ? "settings.advanced.translateToEnglish.descriptionUnsupported"
          : "settings.advanced.translateToEnglish.descriptionNonWhisper";
        return t(key, {
          model: currentModelInfo.name,
        });
      }

      return t("settings.advanced.translateToEnglish.description");
    }, [t, currentModel, currentModelInfo, supportsTranslation]);

    // Listen for model state changes to update UI reactively
    useEffect(() => {
      const modelStateUnlisten = listen("model-state-changed", () => {
        loadCurrentModel();
      });

      return () => {
        modelStateUnlisten.then((fn) => fn());
      };
    }, [loadCurrentModel]);

    return (
      <ToggleSwitch
        checked={translateToEnglish}
        onChange={(enabled) => updateSetting("translate_to_english", enabled)}
        isUpdating={isUpdating("translate_to_english")}
        disabled={isDisabledTranslation}
        label={t("settings.advanced.translateToEnglish.label")}
        description={description}
        descriptionMode={descriptionMode}
        grouped={grouped}
        tooltipPosition="bottom"
      />
    );
  },
);
