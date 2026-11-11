import React, { useMemo, useState } from "react";
import {
  Badge,
  Button,
  Flex,
  IconButton,
  Popover,
  ScrollArea,
  Text,
  TextField,
} from "@radix-ui/themes";
import { IconCheck, IconPlus, IconSearch, IconX } from "@tabler/icons-react";
import { useTranslation } from "react-i18next";
import { LANGUAGES } from "../../lib/constants/languages";
import { useSettings } from "../../hooks/useSettings";
import { isComposingKeyEvent } from "../../lib/utils/keyboard";
import { SettingContainer } from "../ui/SettingContainer";

interface PreferredLanguagesProps {
  descriptionMode?: "inline" | "tooltip";
  grouped?: boolean;
}

const SELECTABLE_LANGUAGES = LANGUAGES.filter((lang) => lang.value !== "auto");

const getLanguageLabel = (code: string): string =>
  SELECTABLE_LANGUAGES.find((lang) => lang.value === code)?.label ?? code;

/**
 * Configures `spoken_languages`: the ordered set of languages the user speaks,
 * used by the spoken-language detector and Auto fallback policy.
 */
export const PreferredLanguages: React.FC<PreferredLanguagesProps> = ({
  descriptionMode = "inline",
  grouped = false,
}) => {
  const { t } = useTranslation();
  const { getSetting, updateSetting, isUpdating } = useSettings();
  const spokenLanguages = getSetting("spoken_languages") ?? [];
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    const matches = q
      ? SELECTABLE_LANGUAGES.filter(
          (lang) =>
            lang.label.toLowerCase().includes(q) ||
            lang.value.toLowerCase().includes(q),
        )
      : SELECTABLE_LANGUAGES;
    return [
      ...matches.filter((l) => spokenLanguages.includes(l.value)),
      ...matches.filter((l) => !spokenLanguages.includes(l.value)),
    ];
  }, [query, spokenLanguages]);

  const toggleLanguage = async (code: string) => {
    const exists = spokenLanguages.includes(code);
    const next = exists
      ? spokenLanguages.filter((item) => item !== code)
      : [...spokenLanguages, code];
    await updateSetting("spoken_languages", next);
  };

  return (
    <SettingContainer
      title={t("settings.general.spokenLanguages.title")}
      description={t("settings.general.spokenLanguages.description")}
      descriptionMode={descriptionMode}
      grouped={grouped}
    >
      <Flex align="center" gap="2" wrap="wrap" justify="end">
        {spokenLanguages.map((code) => (
          <Badge key={code} size="2" variant="soft" color="gray">
            <Flex align="center" gap="1">
              <Text size="1">{getLanguageLabel(code)}</Text>
              <button
                type="button"
                aria-label={t("settings.general.spokenLanguages.remove", {
                  language: getLanguageLabel(code),
                })}
                disabled={isUpdating("spoken_languages")}
                onClick={() => toggleLanguage(code)}
                className="inline-flex items-center justify-center rounded-sm p-0.5 opacity-70 hover:opacity-100 cursor-pointer"
              >
                <IconX size={11} />
              </button>
            </Flex>
          </Badge>
        ))}

        <Popover.Root
          open={open}
          onOpenChange={(nextOpen) => {
            setOpen(nextOpen);
            if (!nextOpen) setQuery("");
          }}
        >
          <Popover.Trigger>
            <Button
              size="1"
              variant="soft"
              color="gray"
              disabled={isUpdating("spoken_languages")}
              aria-label={t("settings.general.spokenLanguages.add")}
            >
              <IconPlus size={13} />
              {t("settings.general.spokenLanguages.add")}
            </Button>
          </Popover.Trigger>
          <Popover.Content width="260px" align="end">
            <Flex direction="column" gap="2">
              <TextField.Root
                size="2"
                value={query}
                placeholder={t("settings.general.language.searchPlaceholder")}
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
                {query && (
                  <TextField.Slot side="right">
                    <IconButton
                      size="1"
                      variant="ghost"
                      color="gray"
                      onClick={() => setQuery("")}
                    >
                      <IconX size={12} />
                    </IconButton>
                  </TextField.Slot>
                )}
              </TextField.Root>
              <ScrollArea type="auto" style={{ maxHeight: 220 }}>
                <Flex direction="column" gap="1">
                  {filtered.length === 0 ? (
                    <Text size="1" color="gray" align="center" className="py-2">
                      {t("settings.general.language.noResults")}
                    </Text>
                  ) : (
                    filtered.map((lang) => {
                      const selected = spokenLanguages.includes(lang.value);
                      return (
                        <Button
                          key={lang.value}
                          size="1"
                          variant={selected ? "soft" : "ghost"}
                          color={selected ? undefined : "gray"}
                          onClick={() => toggleLanguage(lang.value)}
                          className="!justify-between !w-full"
                        >
                          <Text size="2">{lang.label}</Text>
                          {selected && <IconCheck size={14} />}
                        </Button>
                      );
                    })
                  )}
                </Flex>
              </ScrollArea>
            </Flex>
          </Popover.Content>
        </Popover.Root>
      </Flex>
    </SettingContainer>
  );
};
