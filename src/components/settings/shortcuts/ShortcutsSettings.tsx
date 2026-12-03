import { Flex } from "@radix-ui/themes";
import React from "react";
import { useTranslation } from "react-i18next";
import { useSettings } from "../../../hooks/useSettings";
import { SettingsGroup } from "../../ui/SettingsGroup";
import { VotypeShortcut } from "../VotypeShortcut";

export const ShortcutsSettings: React.FC = () => {
  const { t } = useTranslation();
  const { getSetting, settings } = useSettings();

  const activationMode = getSetting("activation_mode") || "toggle";
  const debugMode = settings?.debug_mode ?? false;

  return (
    <Flex direction="column" className="max-w-5xl w-full mx-auto space-y-6">
      <SettingsGroup title={t("settings.shortcuts.groups.dictation")}>
        <VotypeShortcut
          shortcutId="transcribe"
          descriptionMode="inline"
          grouped={true}
        />
        <VotypeShortcut
          shortcutId="invoke_skill"
          descriptionMode="inline"
          grouped={true}
        />
        <VotypeShortcut
          shortcutId="transcribe_raw"
          descriptionMode="inline"
          grouped={true}
          clearable={true}
        />
      </SettingsGroup>

      <SettingsGroup title={t("settings.shortcuts.groups.textActions")}>
        <VotypeShortcut
          shortcutId="transform_typed_text"
          descriptionMode="inline"
          grouped={true}
          clearable={true}
        />
        <VotypeShortcut
          shortcutId="paste_first_entry"
          descriptionMode="inline"
          grouped={true}
        />
      </SettingsGroup>

      <SettingsGroup title={t("settings.shortcuts.groups.app")}>
        <VotypeShortcut
          shortcutId="open_settings"
          descriptionMode="inline"
          grouped={true}
        />
        {debugMode ? (
          <VotypeShortcut
            shortcutId="cancel"
            descriptionMode="inline"
            grouped={true}
            disabled={activationMode === "hold"}
          />
        ) : null}
      </SettingsGroup>
    </Flex>
  );
};
