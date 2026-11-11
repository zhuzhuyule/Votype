import React from "react";
import { Badge, Flex, Text } from "@radix-ui/themes";
import { IconDownload, IconLoader2 } from "@tabler/icons-react";
import { useTranslation } from "react-i18next";
import { useSettings } from "../../hooks/useSettings";
import {
  LANGUAGE_DETECTOR_SIZE,
  useLanguageDetector,
} from "../../hooks/useLanguageDetector";
import { SettingContainer } from "../ui/SettingContainer";
import { ToggleSwitch } from "../ui/ToggleSwitch";

interface LanguageDetectionProps {
  descriptionMode?: "tooltip" | "inline";
  grouped?: boolean;
}

/**
 * Use the standalone spoken-language detector for every non-streaming model so
 * Auto only chooses among the user's configured spoken languages.
 */
export const LanguageDetection: React.FC<LanguageDetectionProps> = ({
  descriptionMode = "tooltip",
  grouped = false,
}) => {
  const { t } = useTranslation();
  const { getSetting, updateSetting, isUpdating } = useSettings();
  const mode = getSetting("language_detection") ?? "when_needed";
  const detector = useLanguageDetector();
  const missing = detector.downloaded === false;
  const checked = mode === "always" && (!missing || detector.downloading);

  const handleChange = async (on: boolean) => {
    await updateSetting("language_detection", on ? "always" : "when_needed");
    if (on && missing) {
      await detector.download();
    }
  };

  return (
    <SettingContainer
      title={t("settings.advanced.languageDetection.title")}
      description={t("settings.advanced.languageDetection.description")}
      descriptionMode={descriptionMode}
      grouped={grouped}
    >
      <Flex align="center" gap="3">
        {missing && (
          <Badge
            size="1"
            color={detector.downloading ? "blue" : "gray"}
            variant="soft"
            title={t(
              detector.downloading
                ? "settings.advanced.languageDetection.downloadingHint"
                : "settings.advanced.languageDetection.downloadHint",
            )}
          >
            <Flex align="center" gap="1">
              {detector.downloading ? (
                <>
                  <IconLoader2 size={12} className="animate-spin" />
                  <Text size="1">{detector.percent}%</Text>
                </>
              ) : (
                <>
                  <IconDownload size={12} />
                  <Text size="1">{LANGUAGE_DETECTOR_SIZE}</Text>
                </>
              )}
            </Flex>
          </Badge>
        )}
        <ToggleSwitch
          checked={checked}
          onChange={handleChange}
          isUpdating={isUpdating("language_detection")}
          label={t("settings.advanced.languageDetection.title")}
          description=""
          grouped={false}
          descriptionMode="inline"
        />
      </Flex>
    </SettingContainer>
  );
};
