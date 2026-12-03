// ModelFilters - Streamlined filter toolbar and collapsible drawer for ASR models

import {
  Badge,
  Box,
  Button,
  Flex,
  IconButton,
  Text,
  TextField,
} from "@radix-ui/themes";
import {
  IconAdjustmentsHorizontal,
  IconRefresh,
  IconSearch,
  IconX,
} from "@tabler/icons-react";
import { TFunction } from "i18next";
import React, { useCallback, useId, useMemo, useState } from "react";
import { ALL_LANGUAGE_KEYS, TYPE_KEYS } from "../constants";
import type { LanguageKey, ModeKey, StatusFilter, TypeKey } from "../types";
import { orderLanguage, orderType, toggleSetValue } from "../utils";

export interface ModelFiltersProps {
  t: TFunction;
  query?: string;
  setQuery?: (value: string) => void;
  statusFilter: StatusFilter;
  setStatusFilter: (value: StatusFilter) => void;
  modeFilter: Set<ModeKey>;
  setModeFilter: React.Dispatch<React.SetStateAction<Set<ModeKey>>>;
  languageFilter: Set<LanguageKey>;
  setLanguageFilter: React.Dispatch<React.SetStateAction<Set<LanguageKey>>>;
  typeFilter: Set<TypeKey>;
  setTypeFilter: React.Dispatch<React.SetStateAction<Set<TypeKey>>>;
  onReset: () => void;
  disabled?: boolean;
  extraActions?: React.ReactNode;
  isDrawerOpen?: boolean;
  onDrawerOpenChange?: (open: boolean) => void;
}

export const ModelFilters: React.FC<ModelFiltersProps> = ({
  t,
  query,
  setQuery,
  statusFilter,
  setStatusFilter,
  modeFilter,
  setModeFilter,
  languageFilter,
  setLanguageFilter,
  typeFilter,
  setTypeFilter,
  onReset,
  disabled = false,
  extraActions,
  isDrawerOpen,
  onDrawerOpenChange,
}) => {
  const drawerId = useId();
  const [internalOpen, setInternalOpen] = useState(false);
  const isOpen = isDrawerOpen !== undefined ? isDrawerOpen : internalOpen;

  const setIsOpen = useCallback(
    (next: boolean | ((prev: boolean) => boolean)) => {
      const newVal = typeof next === "function" ? next(isOpen) : next;
      if (onDrawerOpenChange) {
        onDrawerOpenChange(newVal);
      } else {
        setInternalOpen(newVal);
      }
    },
    [isOpen, onDrawerOpenChange],
  );

  const fineGrainedCount = useMemo(() => {
    let count = 0;
    count += typeFilter.size;
    count += languageFilter.size;
    if (modeFilter.size === 1) count += 1;
    return count;
  }, [typeFilter, languageFilter, modeFilter]);

  const hasActiveFilters = useMemo(() => {
    const hasQuery = Boolean(query && query.trim().length > 0);
    const hasStatus = statusFilter !== "all";
    const hasLang = languageFilter.size > 0;
    const hasType = typeFilter.size > 0;
    const hasMode = modeFilter.size !== 2;
    return hasQuery || hasStatus || hasLang || hasType || hasMode;
  }, [query, statusFilter, languageFilter, typeFilter, modeFilter]);

  const handleReset = useCallback(() => {
    onReset();
    setIsOpen(false);
  }, [onReset, setIsOpen]);

  return (
    <Flex direction="column" gap="2" className="w-full">
      {/* Primary single-row toolbar */}
      <Flex gap="2" align="center" justify="between" wrap="wrap">
        {/* Left: Search input + high-frequency pill filters */}
        <Flex gap="2" align="center" wrap="wrap" className="flex-1 min-w-0">
          {setQuery !== undefined && (
            <Box className="w-52 min-w-[160px] flex-shrink-0">
              <TextField.Root
                size="2"
                placeholder={t("settings.asrModels.library.searchPlaceholder")}
                value={query ?? ""}
                onChange={(e) => setQuery(e.target.value)}
              >
                <TextField.Slot>
                  <IconSearch className="w-4 h-4 text-gray-400" />
                </TextField.Slot>
                {Boolean(query) && (
                  <TextField.Slot>
                    <IconButton
                      size="1"
                      variant="ghost"
                      color="gray"
                      onClick={() => setQuery("")}
                    >
                      <IconX className="w-3.5 h-3.5" />
                    </IconButton>
                  </TextField.Slot>
                )}
              </TextField.Root>
            </Box>
          )}

          {/* High-frequency status pills */}
          <Flex gap="2" align="center" wrap="wrap">
            <Badge
              size="2"
              variant={
                statusFilter === "all" && languageFilter.size === 0
                  ? "solid"
                  : "outline"
              }
              color={
                statusFilter === "all" && languageFilter.size === 0
                  ? "blue"
                  : "gray"
              }
              style={{ cursor: "pointer" }}
              onClick={() => {
                setStatusFilter("all");
                setLanguageFilter(new Set());
              }}
            >
              {t("settings.asrModels.filters.all")}
            </Badge>

            {(["downloaded", "recommended", "favorites"] as const).map(
              (value) => (
                <Badge
                  key={value}
                  size="2"
                  variant={statusFilter === value ? "solid" : "outline"}
                  color={statusFilter === value ? "blue" : "gray"}
                  style={{ cursor: "pointer" }}
                  onClick={() => setStatusFilter(value)}
                >
                  {t(`settings.asrModels.filters.${value}`)}
                </Badge>
              ),
            )}

            <Box className="w-[1px] h-4 bg-[var(--gray-6)] self-center mx-1 opacity-70" />

            {/* High-frequency language pills (zh, en) */}
            <Badge
              size="2"
              variant={languageFilter.has("zh") ? "solid" : "outline"}
              color={languageFilter.has("zh") ? "blue" : "gray"}
              style={{ cursor: "pointer" }}
              onClick={() => setLanguageFilter((s) => toggleSetValue(s, "zh"))}
            >
              {t("settings.asrModels.languages.zh")}
            </Badge>

            <Badge
              size="2"
              variant={languageFilter.has("en") ? "solid" : "outline"}
              color={languageFilter.has("en") ? "blue" : "gray"}
              style={{ cursor: "pointer" }}
              onClick={() => setLanguageFilter((s) => toggleSetValue(s, "en"))}
            >
              {t("settings.asrModels.languages.en")}
            </Badge>
          </Flex>
        </Flex>

        {/* Right actions: Reset, More Filters drawer toggle, Extra actions */}
        <Flex gap="2" align="center" className="flex-shrink-0">
          {hasActiveFilters && (
            <Button
              size="2"
              variant="ghost"
              color="gray"
              onClick={handleReset}
              disabled={disabled}
            >
              <IconRefresh className="w-3.5 h-3.5" />
              {t("settings.asrModels.filters.resetAll")}
            </Button>
          )}

          <Button
            size="2"
            variant={isOpen ? "soft" : "outline"}
            color={fineGrainedCount > 0 ? "blue" : "gray"}
            onClick={() => setIsOpen((prev) => !prev)}
            aria-expanded={isOpen}
            aria-controls={drawerId}
          >
            <IconAdjustmentsHorizontal className="w-3.5 h-3.5" />
            {isOpen
              ? t("settings.asrModels.filters.collapseFilters")
              : t("settings.asrModels.filters.moreFilters")}
            {fineGrainedCount > 0 && (
              <Badge size="1" color="blue" variant="solid" className="ml-1">
                {fineGrainedCount}
              </Badge>
            )}
          </Button>

          {extraActions}
        </Flex>
      </Flex>

      {/* Collapsible drawer for fine-grained multi-dimensional filters */}
      <div
        id={drawerId}
        aria-hidden={!isOpen}
        className={`grid transition-all duration-200 ease-in-out ${
          isOpen
            ? "grid-rows-[1fr] opacity-100 mt-1"
            : "grid-rows-[0fr] opacity-0 pointer-events-none"
        }`}
      >
        <div className="overflow-hidden">
          <Flex
            direction="column"
            gap="3"
            p="3"
            className="rounded-lg border border-[var(--gray-4)] bg-[var(--gray-2)]/60"
          >
            {/* Mode filter row */}
            <Flex gap="2" wrap="wrap" align="center">
              <Text
                size="1"
                className="text-gray-400 dark:text-gray-500 w-12 flex-shrink-0"
              >
                {t("settings.asrModels.filters.mode")}
              </Text>
              {(["asr", "punctuation"] as const).map((mode) => (
                <Badge
                  key={mode}
                  size="2"
                  variant={modeFilter.has(mode) ? "solid" : "outline"}
                  color={modeFilter.has(mode) ? "blue" : "gray"}
                  style={{ cursor: "pointer" }}
                  onClick={() => setModeFilter((s) => toggleSetValue(s, mode))}
                >
                  {t(`settings.asrModels.groups.${mode}`)}
                </Badge>
              ))}
            </Flex>

            {/* Language filter row */}
            <Flex gap="2" wrap="wrap" align="center">
              <Text
                size="1"
                className="text-gray-400 dark:text-gray-500 w-12 flex-shrink-0"
              >
                {t("settings.asrModels.filters.language")}
              </Text>
              {ALL_LANGUAGE_KEYS.slice()
                .sort((a, b) => orderLanguage(a) - orderLanguage(b))
                .map((k) => (
                  <Badge
                    key={k}
                    size="2"
                    variant={languageFilter.has(k) ? "solid" : "outline"}
                    color={languageFilter.has(k) ? "blue" : "gray"}
                    style={{ cursor: "pointer" }}
                    onClick={() =>
                      setLanguageFilter((s) => toggleSetValue(s, k))
                    }
                  >
                    {t(`settings.asrModels.languages.${k}`)}
                  </Badge>
                ))}
            </Flex>

            {/* Type filter row */}
            <Flex gap="2" wrap="wrap" align="center">
              <Text
                size="1"
                className="text-gray-400 dark:text-gray-500 w-12 flex-shrink-0"
              >
                {t("settings.asrModels.filters.type")}
              </Text>
              {TYPE_KEYS.slice()
                .sort((a, b) => orderType(a) - orderType(b))
                .map((k) => (
                  <Badge
                    key={k}
                    size="2"
                    variant={typeFilter.has(k) ? "solid" : "outline"}
                    color={typeFilter.has(k) ? "blue" : "gray"}
                    style={{ cursor: "pointer" }}
                    onClick={() => setTypeFilter((s) => toggleSetValue(s, k))}
                  >
                    {t(`settings.asrModels.typeChips.${k}`).replace(
                      /^Sherpa\s+/i,
                      "",
                    )}
                  </Badge>
                ))}
            </Flex>
          </Flex>
        </div>
      </div>
    </Flex>
  );
};
