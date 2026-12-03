import { Button, Flex, Select, Text } from "@radix-ui/themes";
import { IconChevronDown, IconChevronRight } from "@tabler/icons-react";
import React, { useState } from "react";
import { useTranslation } from "react-i18next";
import { useSettings } from "../../../hooks/useSettings";
import { SettingContainer } from "../../ui/SettingContainer";
import { SettingsGroup } from "../../ui/SettingsGroup";
import { ToggleSwitch } from "../../ui/ToggleSwitch";
import { AlwaysOnMicrophone } from "../AlwaysOnMicrophone";
import { AirPodsMode } from "../AirPodsMode";
import { AudioInputAutoEnhance } from "../AudioInputAutoEnhance";
import { AppendTrailingSpace } from "../AppendTrailingSpace";
import { AudioFeedback } from "../AudioFeedback";
import { AutostartToggle } from "../AutostartToggle";
import { ClipboardHandlingSetting } from "../ClipboardHandling";
import { LanguageSelector } from "../LanguageSelector";
import { PreferredLanguages } from "../PreferredLanguages";
import { MicrophoneSelector } from "../MicrophoneSelector";
import { MuteWhileRecording } from "../MuteWhileRecording";
import { OutputDeviceSelector } from "../OutputDeviceSelector";
import { PasteMethodSetting } from "../PasteMethod";
import { ActivationMode } from "../PushToTalk";
import { HoldThreshold } from "../HoldThreshold";
import { InsertBlacklistToggle } from "../InsertBlacklistToggle";
import { RemoteRecordToggle } from "../RemoteRecordToggle";
import { ShowOverlay } from "../ShowOverlay";
import { SoundPicker } from "../SoundPicker";
import { StartHidden } from "../StartHidden";
import { UpdateChecksToggle } from "../UpdateChecksToggle";
import { VolumeSlider } from "../VolumeSlider";
import { FONT_FAMILY_LABELS, FONT_FAMILY_MAP } from "../../../lib/theme";
import { useTheme } from "../../theme/RadixThemeProvider";

export const GeneralSettings: React.FC = () => {
  const { t } = useTranslation();
  const {
    audioFeedbackEnabled,
    expertMode,
    getSetting,
    updateSetting,
    isUpdating,
  } = useSettings();
  const { fontFamily, setFontFamily } = useTheme();
  const [showMoreOptions, setShowMoreOptions] = useState(false);

  const screenVocabEnabled = getSetting("screen_vocabulary_enabled") ?? true;
  const spokenFormattingEnabled =
    getSetting("spoken_formatting_enabled") ?? false;
  const muteWhileRecording = getSetting("mute_while_recording") ?? false;
  const muteSpeakersOnly = getSetting("mute_speakers_only") ?? true;

  const previewText =
    "The quick brown fox jumps over the lazy dog — 语音转写 Votype 0123"; // i18n-ignore (font rendering sample, intentionally bilingual)
  const previewTextCJK =
    "敏捷的棕色狐狸跳过了那只懒狗。Votype 让语音输入更顺滑。"; // i18n-ignore (font rendering sample, intentionally bilingual)

  return (
    <Flex direction="column" className="max-w-5xl w-full mx-auto space-y-6">
      {/* Transcription & Recognition Context */}
      <SettingsGroup title={t("settings.general.groups.transcription")}>
        <PreferredLanguages descriptionMode="inline" grouped={true} />
        <LanguageSelector descriptionMode="inline" grouped={true} />
        <ToggleSwitch
          checked={screenVocabEnabled}
          onChange={(enabled) =>
            updateSetting("screen_vocabulary_enabled", enabled)
          }
          isUpdating={isUpdating("screen_vocabulary_enabled")}
          label={t("settings.general.screenVocabulary.label")}
          description={t("settings.general.screenVocabulary.description")}
          descriptionMode="inline"
          grouped={true}
        />
        <ToggleSwitch
          checked={spokenFormattingEnabled}
          onChange={(enabled) =>
            updateSetting("spoken_formatting_enabled", enabled)
          }
          isUpdating={isUpdating("spoken_formatting_enabled")}
          label={t("settings.general.spokenFormatting.label")}
          description={t("settings.general.spokenFormatting.description")}
          descriptionMode="inline"
          grouped={true}
        />
      </SettingsGroup>

      {/* Core Voice Input */}
      <SettingsGroup title={t("settings.general.groups.recording")}>
        <MicrophoneSelector descriptionMode="inline" grouped={true} />
        <ActivationMode descriptionMode="inline" grouped={true} />
        <HoldThreshold descriptionMode="inline" grouped={true} />
        <MuteWhileRecording descriptionMode="inline" grouped={true} />
        {muteWhileRecording && (
          <ToggleSwitch
            checked={muteSpeakersOnly}
            onChange={(enabled) => updateSetting("mute_speakers_only", enabled)}
            isUpdating={isUpdating("mute_speakers_only")}
            label={t("settings.general.muteSpeakersOnly.label")}
            description={t("settings.general.muteSpeakersOnly.description")}
            descriptionMode="inline"
            grouped={true}
          />
        )}
      </SettingsGroup>

      {/* Text Input/Output */}
      <SettingsGroup title={t("settings.advanced.groups.inputOutput")}>
        <PasteMethodSetting descriptionMode="inline" grouped={true} />
        <ClipboardHandlingSetting descriptionMode="inline" grouped={true} />
        <AppendTrailingSpace descriptionMode="inline" grouped={true} />
      </SettingsGroup>

      {/* Collapsible low-frequency options: Startup, Mic Details, Sound & Font */}
      <div>
        <Button
          variant="soft"
          color="gray"
          size="2"
          onClick={() => setShowMoreOptions((prev) => !prev)}
        >
          {showMoreOptions ? (
            <IconChevronDown size={15} />
          ) : (
            <IconChevronRight size={15} />
          )}
          {t("settings.general.moreOptions")}
        </Button>
      </div>

      {showMoreOptions && (
        <Flex direction="column" className="space-y-6">
          <SettingsGroup title={t("settings.advanced.groups.startup")}>
            <AutostartToggle descriptionMode="inline" grouped={true} />
            <ShowOverlay descriptionMode="inline" grouped={true} />
            {expertMode && (
              <>
                <StartHidden descriptionMode="inline" grouped={true} />
                <UpdateChecksToggle descriptionMode="inline" grouped={true} />
              </>
            )}
          </SettingsGroup>

          <SettingsGroup title={t("settings.general.groups.recordingDetails")}>
            <AudioInputAutoEnhance descriptionMode="inline" grouped={true} />
            <RemoteRecordToggle descriptionMode="inline" grouped={true} />
            <InsertBlacklistToggle descriptionMode="inline" grouped={true} />
            {expertMode && (
              <>
                <AlwaysOnMicrophone descriptionMode="inline" grouped={true} />
                <AirPodsMode descriptionMode="inline" grouped={true} />
              </>
            )}
          </SettingsGroup>

          <SettingsGroup title={t("settings.sound.title")}>
            <AudioFeedback descriptionMode="inline" grouped={true} />
            <SoundPicker
              label={t("settings.debug.soundTheme.label")}
              description={t("settings.debug.soundTheme.description")}
            />
            <OutputDeviceSelector
              descriptionMode="inline"
              grouped={true}
              disabled={!audioFeedbackEnabled}
            />
            <VolumeSlider disabled={!audioFeedbackEnabled} />
          </SettingsGroup>

          <SettingsGroup title={t("settings.general.font.title")}>
            <SettingContainer
              title={t("settings.general.font.interfaceFont")}
              description={t("settings.general.font.description")}
              layout="stacked"
              descriptionMode="inline"
            >
              <Flex direction="column" gap="3" className="w-full">
                <Select.Root
                  value={fontFamily}
                  onValueChange={(value) => setFontFamily(value)}
                >
                  <Select.Trigger className="w-fit min-w-[260px]" />
                  <Select.Content>
                    {Object.keys(FONT_FAMILY_MAP).map((key) => (
                      <Select.Item key={key} value={key}>
                        <span
                          style={{ fontFamily: FONT_FAMILY_MAP[key] }}
                          className="inline-block"
                        >
                          {FONT_FAMILY_LABELS[key] ?? key}
                        </span>
                      </Select.Item>
                    ))}
                  </Select.Content>
                </Select.Root>

                <Flex direction="column" gap="2">
                  <Text size="1" color="gray">
                    {t("settings.general.font.previewLabel")}
                  </Text>
                  <div
                    className="rounded-md border border-gray-a5 bg-gray-a2 p-3"
                    style={{
                      fontFamily:
                        FONT_FAMILY_MAP[fontFamily] ?? FONT_FAMILY_MAP.default,
                    }}
                  >
                    <div style={{ fontSize: 16, lineHeight: 1.6 }}>
                      {previewText}
                    </div>
                    <div
                      style={{ fontSize: 13, lineHeight: 1.6, opacity: 0.8 }}
                      className="mt-1"
                    >
                      {previewTextCJK}
                    </div>
                  </div>
                </Flex>
              </Flex>
            </SettingContainer>
          </SettingsGroup>
        </Flex>
      )}
    </Flex>
  );
};

export default GeneralSettings;
