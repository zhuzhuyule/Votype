import {
  Badge,
  Box,
  Button,
  Flex,
  Popover,
  ScrollArea,
  Select,
  Text,
  TextField,
} from "@radix-ui/themes";
import {
  IconArrowRight,
  IconCheck,
  IconPlus,
  IconSearch,
  IconX,
} from "@tabler/icons-react";
import { invoke } from "@tauri-apps/api/core";
import React, { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { SUPPORTED_LANGUAGES } from "../../../i18n";
import { useSettings } from "../../../hooks/useSettings";
import { LANGUAGES } from "../../../lib/constants/languages";
import { isComposingKeyEvent } from "../../../lib/utils/keyboard";
import { VotypeHand } from "../../icons/VotypeHand";

interface WelcomeStepProps {
  onNext: () => void;
}

const APP_LANGUAGE_STORAGE_KEY = "votype-app-language";
const SELECTABLE_LANGUAGES = LANGUAGES.filter((lang) => lang.value !== "auto");

const getLanguageLabel = (code: string): string =>
  SELECTABLE_LANGUAGES.find((lang) => lang.value === code)?.label ?? code;

const suggestedStarterLanguages = (appLang: string): string[] => {
  const base = appLang.split(/[-_]/)[0].toLowerCase();
  if (base === "zh") return ["zh-Hans", "en"];
  const known = SELECTABLE_LANGUAGES.find(
    (l) => l.value.toLowerCase() === base,
  );
  if (known && known.value !== "en") return [known.value, "en"];
  return ["en"];
};

const WelcomeStep: React.FC<WelcomeStepProps> = ({ onNext }) => {
  const { t, i18n } = useTranslation();
  const { getSetting, updateSetting, isUpdating } = useSettings();
  const [showContent, setShowContent] = useState(false);
  const [pickerOpen, setPickerOpen] = useState(false);
  const [query, setQuery] = useState("");

  const spokenLanguages = getSetting("spoken_languages") ?? [];

  useEffect(() => {
    const timer = setTimeout(() => setShowContent(true), 450);
    return () => clearTimeout(timer);
  }, []);

  // Seed default spoken languages once when arriving on a fresh profile.
  useEffect(() => {
    if (spokenLanguages.length === 0) {
      const defaults = suggestedStarterLanguages(i18n.language || "en");
      void updateSetting("spoken_languages", defaults);
    }
  }, [spokenLanguages.length, i18n.language, updateSetting]);

  const handleAppLanguageChange = (langCode: string) => {
    void i18n.changeLanguage(langCode);
    localStorage.setItem(APP_LANGUAGE_STORAGE_KEY, langCode);
    void invoke("change_app_language_setting", { language: langCode });
  };

  const toggleSpokenLanguage = async (code: string) => {
    const exists = spokenLanguages.includes(code);
    if (exists && spokenLanguages.length <= 1) return;
    const next = exists
      ? spokenLanguages.filter((item) => item !== code)
      : [...spokenLanguages, code];
    await updateSetting("spoken_languages", next);
  };

  const filteredLanguages = useMemo(() => {
    const q = query.trim().toLowerCase();
    const matches = q
      ? SELECTABLE_LANGUAGES.filter(
          (l) =>
            l.label.toLowerCase().includes(q) ||
            l.value.toLowerCase().includes(q),
        )
      : SELECTABLE_LANGUAGES;
    return [
      ...matches.filter((l) => spokenLanguages.includes(l.value)),
      ...matches.filter((l) => !spokenLanguages.includes(l.value)),
    ];
  }, [query, spokenLanguages]);

  return (
    <Flex
      direction="column"
      align="center"
      justify="center"
      className="h-full w-full relative px-8"
    >
      <Flex
        direction="column"
        align="center"
        justify="center"
        className="w-full transition-all duration-500 ease-out"
        style={{ maxWidth: 560 }}
      >
        <VotypeHand />
        <Flex
          direction="column"
          align="center"
          gap="4"
          className="w-full mt-6 transition-all duration-500 ease-out"
          style={{
            opacity: showContent ? 1 : 0,
            transform: showContent ? "translateY(0)" : "translateY(12px)",
          }}
        >
          <Flex direction="column" align="center" gap="1">
            <Text size="6" weight="bold">
              {t("onboarding.welcome.title")}
            </Text>
            <Text size="2" color="gray" align="center">
              {t("onboarding.welcome.description")}
            </Text>
          </Flex>

          {/* App Language & Spoken Languages setup card */}
          <Box className="w-full rounded-xl border border-(--gray-5) bg-(--color-background) p-4 space-y-4">
            <Flex justify="between" align="center" gap="3">
              <Flex direction="column" gap="1">
                <Text size="2" weight="medium">
                  {t("appLanguage.title")}
                </Text>
                <Text size="1" color="gray">
                  {t("appLanguage.description")}
                </Text>
              </Flex>
              <Select.Root
                value={i18n.language}
                onValueChange={handleAppLanguageChange}
              >
                <Select.Trigger />
                <Select.Content>
                  {SUPPORTED_LANGUAGES.map((lang) => (
                    <Select.Item key={lang.code} value={lang.code}>
                      {lang.nativeName}
                    </Select.Item>
                  ))}
                </Select.Content>
              </Select.Root>
            </Flex>

            <Box className="border-t border-(--gray-4) pt-4">
              <Flex justify="between" align="start" gap="3">
                <Flex direction="column" gap="1" className="min-w-0 flex-1">
                  <Text size="2" weight="medium">
                    {t("settings.general.spokenLanguages.title")}
                  </Text>
                  <Text size="1" color="gray">
                    {t("onboarding.welcome.spokenHint")}
                  </Text>
                </Flex>
                <Flex align="center" gap="1" wrap="wrap" justify="end">
                  {spokenLanguages.map((code) => (
                    <Badge key={code} size="2" variant="soft" color="gray">
                      <Flex align="center" gap="1">
                        <Text size="1">{getLanguageLabel(code)}</Text>
                        {spokenLanguages.length > 1 && (
                          <button
                            type="button"
                            aria-label={t(
                              "settings.general.spokenLanguages.remove",
                              { language: getLanguageLabel(code) },
                            )}
                            disabled={isUpdating("spoken_languages")}
                            onClick={() => void toggleSpokenLanguage(code)}
                            className="inline-flex items-center justify-center rounded-sm p-0.5 opacity-70 hover:opacity-100 cursor-pointer"
                          >
                            <IconX size={11} />
                          </button>
                        )}
                      </Flex>
                    </Badge>
                  ))}
                  <Popover.Root
                    open={pickerOpen}
                    onOpenChange={(open) => {
                      setPickerOpen(open);
                      if (!open) setQuery("");
                    }}
                  >
                    <Popover.Trigger>
                      <Button size="1" variant="soft" color="gray">
                        <IconPlus size={13} />
                        {t("settings.general.spokenLanguages.add")}
                      </Button>
                    </Popover.Trigger>
                    <Popover.Content width="240px" align="end">
                      <Flex direction="column" gap="2">
                        <TextField.Root
                          size="2"
                          value={query}
                          placeholder={t(
                            "settings.general.language.searchPlaceholder",
                          )}
                          onChange={(e) => setQuery(e.target.value)}
                          onKeyDown={(e) => {
                            if (isComposingKeyEvent(e.nativeEvent)) return;
                            if (e.key === "Escape" && query) {
                              e.stopPropagation();
                              setQuery("");
                            }
                          }}
                        >
                          <TextField.Slot>
                            <IconSearch size={14} />
                          </TextField.Slot>
                        </TextField.Root>
                        <ScrollArea type="auto" style={{ maxHeight: 200 }}>
                          <Flex direction="column" gap="1">
                            {filteredLanguages.map((lang) => {
                              const selected = spokenLanguages.includes(
                                lang.value,
                              );
                              return (
                                <Button
                                  key={lang.value}
                                  size="1"
                                  variant={selected ? "soft" : "ghost"}
                                  color={selected ? undefined : "gray"}
                                  onClick={() =>
                                    void toggleSpokenLanguage(lang.value)
                                  }
                                  className="!justify-between !w-full"
                                >
                                  <Text size="2">{lang.label}</Text>
                                  {selected && <IconCheck size={14} />}
                                </Button>
                              );
                            })}
                          </Flex>
                        </ScrollArea>
                      </Flex>
                    </Popover.Content>
                  </Popover.Root>
                </Flex>
              </Flex>
            </Box>
          </Box>

          <Button size="3" onClick={onNext} className="w-full mt-2">
            {t("onboarding.welcome.continue")}
            <IconArrowRight size={18} />
          </Button>
        </Flex>
      </Flex>
    </Flex>
  );
};

export default WelcomeStep;
