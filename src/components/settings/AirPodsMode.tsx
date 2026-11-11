import { type as osType } from "@tauri-apps/plugin-os";
import React from "react";
import { useTranslation } from "react-i18next";
import { useSettings } from "../../hooks/useSettings";
import { ToggleSwitch } from "../ui/ToggleSwitch";

interface AirPodsModeProps {
  descriptionMode?: "inline" | "tooltip";
  grouped?: boolean;
}

export const AirPodsMode: React.FC<AirPodsModeProps> = React.memo(
  ({ descriptionMode = "tooltip", grouped = false }) => {
    const { t } = useTranslation();
    const { getSetting, updateSetting, isUpdating } = useSettings();

    if (osType() !== "macos") {
      return null;
    }

    const enabled = getSetting("airpods_mode") ?? false;

    return (
      <ToggleSwitch
        checked={enabled}
        onChange={(next) => updateSetting("airpods_mode", next)}
        isUpdating={isUpdating("airpods_mode")}
        label={t("settings.advanced.airpodsMode.label")}
        description={t("settings.advanced.airpodsMode.description")}
        descriptionMode={descriptionMode}
        grouped={grouped}
      />
    );
  },
);
