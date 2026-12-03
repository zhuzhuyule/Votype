import {
  Badge,
  Button,
  Flex,
  IconButton,
  Text,
  Tooltip,
} from "@radix-ui/themes";
import {
  IconCheck,
  IconDownload,
  IconPlus,
  IconSearch,
  IconTrash,
  IconUpload,
  IconX,
} from "@tabler/icons-react";
import React, { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { Hotword } from "../../../types/hotword";
import { Card } from "../../ui/Card";

interface QuickVocabularyListProps {
  hotwords: Hotword[];
  suggestions: Hotword[];
  loading: boolean;
  onQuickAdd: (target: string, aliases: string[]) => Promise<void>;
  onQuickUpdate: (
    id: number,
    target: string,
    originals: string[],
    hotword: Hotword,
  ) => Promise<void>;
  onDelete: (id: number) => Promise<void>;
  onAcceptSuggestion: (id: number) => Promise<void>;
  onDismissSuggestion: (id: number) => Promise<void>;
  onAcceptAll: () => Promise<void>;
  onDismissAll: () => Promise<void>;
  onImport: () => void;
  onExport: () => void;
}

function parseAliases(raw: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const part of raw.split(/[,，]/)) {
    const trimmed = part.trim();
    if (!trimmed) continue;
    const key = trimmed.toLowerCase();
    if (!seen.has(key)) {
      seen.add(key);
      out.push(trimmed);
    }
  }
  return out;
}

interface QuickRowProps {
  hotword: Hotword;
  onSave: (
    id: number,
    target: string,
    originals: string[],
    hotword: Hotword,
  ) => Promise<void>;
  onDelete: (id: number) => Promise<void>;
  onAdvanceToAdd: () => void;
}

const QuickVocabularyRow: React.FC<QuickRowProps> = ({
  hotword,
  onSave,
  onDelete,
  onAdvanceToAdd,
}) => {
  const { t } = useTranslation();
  const [target, setTarget] = useState(hotword.target);
  const [aliasesText, setAliasesText] = useState(hotword.originals.join(", "));
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    setTarget(hotword.target);
  }, [hotword.id, hotword.target]);

  useEffect(() => {
    setAliasesText(hotword.originals.join(", "));
  }, [hotword.id, hotword.originals]);

  useEffect(() => {
    return () => {
      if (timerRef.current) clearTimeout(timerRef.current);
    };
  }, []);

  const commitSave = (nextTarget: string, nextAliasesRaw: string) => {
    if (timerRef.current) {
      clearTimeout(timerRef.current);
      timerRef.current = null;
    }
    const cleanTarget = nextTarget.trim();
    if (!cleanTarget) {
      setTarget(hotword.target);
      return;
    }
    const nextOriginals = parseAliases(nextAliasesRaw);
    const unchanged =
      cleanTarget === hotword.target &&
      nextOriginals.length === hotword.originals.length &&
      nextOriginals.every((item, idx) => item === hotword.originals[idx]);
    if (!unchanged) {
      void onSave(hotword.id, cleanTarget, nextOriginals, hotword);
    }
  };

  const scheduleSave = (nextTarget: string, nextAliasesRaw: string) => {
    if (timerRef.current) clearTimeout(timerRef.current);
    timerRef.current = setTimeout(() => {
      commitSave(nextTarget, nextAliasesRaw);
    }, 450);
  };

  return (
    <Flex
      align="center"
      gap="2"
      px="3"
      py="2"
      className="border-b border-[var(--gray-3)] last:border-b-0 hover:bg-[var(--gray-2)]/60 transition-colors"
    >
      <input
        type="text"
        value={target}
        onChange={(e) => {
          const val = e.target.value;
          setTarget(val);
          scheduleSave(val, aliasesText);
        }}
        onBlur={() => commitSave(target, aliasesText)}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            commitSave(target, aliasesText);
            onAdvanceToAdd();
          }
        }}
        aria-label={t("hotword.quickList.termColumn")}
        className="w-44 sm:w-52 px-2.5 py-1 text-sm font-medium rounded border border-transparent hover:border-[var(--gray-5)] focus:border-[var(--accent-8)] bg-transparent focus:bg-[var(--gray-1)] text-[var(--gray-12)] focus:outline-none"
      />
      <input
        type="text"
        value={aliasesText}
        placeholder={t("hotword.quickList.aliasesPlaceholder")}
        onChange={(e) => {
          const val = e.target.value;
          setAliasesText(val);
          scheduleSave(target, val);
        }}
        onBlur={() => commitSave(target, aliasesText)}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            commitSave(target, aliasesText);
            onAdvanceToAdd();
          }
        }}
        aria-label={t("hotword.quickList.aliasesColumn")}
        className="flex-1 min-w-0 px-2.5 py-1 text-sm rounded border border-transparent hover:border-[var(--gray-5)] focus:border-[var(--accent-8)] bg-transparent focus:bg-[var(--gray-1)] text-[var(--gray-11)] placeholder:text-[var(--gray-8)] focus:outline-none"
      />
      {hotword.force_replace_originals.length > 0 && (
        <Tooltip content={hotword.force_replace_originals.join(", ")}>
          <Badge size="1" color="amber" variant="soft">
            {t("hotword.quickList.forceCount", {
              count: hotword.force_replace_originals.length,
            })}
          </Badge>
        </Tooltip>
      )}
      <IconButton
        size="1"
        variant="ghost"
        color="red"
        aria-label={t("hotword.editPanel.deleteHotword")}
        onClick={() => void onDelete(hotword.id)}
      >
        <IconTrash size={14} />
      </IconButton>
    </Flex>
  );
};

export const QuickVocabularyList: React.FC<QuickVocabularyListProps> = ({
  hotwords,
  suggestions,
  loading,
  onQuickAdd,
  onQuickUpdate,
  onDelete,
  onAcceptSuggestion,
  onDismissSuggestion,
  onAcceptAll,
  onDismissAll,
  onImport,
  onExport,
}) => {
  const { t } = useTranslation();
  const [newTarget, setNewTarget] = useState("");
  const [newAliases, setNewAliases] = useState("");
  const [searchQuery, setSearchQuery] = useState("");
  const [adding, setAdding] = useState(false);
  const addTargetRef = useRef<HTMLInputElement>(null);

  const filteredHotwords = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    const list = q
      ? hotwords.filter(
          (h) =>
            h.target.toLowerCase().includes(q) ||
            h.originals.some((o) => o.toLowerCase().includes(q)) ||
            h.force_replace_originals.some((o) => o.toLowerCase().includes(q)),
        )
      : hotwords;
    return [...list].sort((a, b) => b.id - a.id);
  }, [hotwords, searchQuery]);

  const handleAddSubmit = async () => {
    const target = newTarget.trim();
    if (!target || adding) return;
    setAdding(true);
    try {
      await onQuickAdd(target, parseAliases(newAliases));
      setNewTarget("");
      setNewAliases("");
      addTargetRef.current?.focus();
    } finally {
      setAdding(false);
    }
  };

  return (
    <Flex direction="column" gap="3">
      {/* Inline quick-add bar (zero modal) */}
      <Card shadow="sm" className="!p-3 border border-[var(--gray-4)]">
        <Flex direction="column" gap="2">
          <Flex align="center" gap="2" wrap="wrap">
            <input
              ref={addTargetRef}
              type="text"
              value={newTarget}
              onChange={(e) => setNewTarget(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  void handleAddSubmit();
                }
              }}
              placeholder={t("hotword.quickList.newTermPlaceholder")}
              className="w-44 sm:w-52 px-3 py-1.5 text-sm rounded-md border border-[var(--gray-5)] bg-[var(--gray-1)] text-[var(--gray-12)] placeholder:text-[var(--gray-9)] focus:outline-none focus:border-[var(--accent-8)]"
            />
            <input
              type="text"
              value={newAliases}
              onChange={(e) => setNewAliases(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  void handleAddSubmit();
                }
              }}
              placeholder={t("hotword.quickList.newAliasesPlaceholder")}
              className="flex-1 min-w-[200px] px-3 py-1.5 text-sm rounded-md border border-[var(--gray-5)] bg-[var(--gray-1)] text-[var(--gray-12)] placeholder:text-[var(--gray-9)] focus:outline-none focus:border-[var(--accent-8)]"
            />
            <Button
              size="2"
              disabled={!newTarget.trim() || adding}
              onClick={() => void handleAddSubmit()}
            >
              <IconPlus size={14} />
              {t("hotword.quickList.addButton")}
            </Button>
          </Flex>
          <Flex align="center" justify="between" gap="2">
            <Flex align="center" gap="2" className="flex-1 max-w-xs">
              <IconSearch size={14} className="text-[var(--gray-9)] shrink-0" />
              <input
                type="text"
                value={searchQuery}
                onChange={(e) => setSearchQuery(e.target.value)}
                placeholder={t("hotword.quickList.searchPlaceholder")}
                className="w-full px-2 py-1 text-xs rounded border border-[var(--gray-4)] bg-transparent text-[var(--gray-12)] placeholder:text-[var(--gray-8)] focus:outline-none focus:border-[var(--accent-8)]"
              />
            </Flex>
            <Flex align="center" gap="1">
              <Tooltip content={t("hotword.tagCloud.import")}>
                <IconButton
                  size="1"
                  variant="soft"
                  color="gray"
                  onClick={onImport}
                >
                  <IconUpload size={14} />
                </IconButton>
              </Tooltip>
              <Tooltip content={t("hotword.tagCloud.export")}>
                <IconButton
                  size="1"
                  variant="soft"
                  color="gray"
                  disabled={hotwords.length === 0}
                  onClick={onExport}
                >
                  <IconDownload size={14} />
                </IconButton>
              </Tooltip>
            </Flex>
          </Flex>
        </Flex>
      </Card>

      {/* AI suggestions bar when present */}
      {suggestions.length > 0 && (
        <Card
          shadow="sm"
          className="!p-3 !bg-[var(--amber-2)]/50 border border-[var(--amber-5)]/60"
        >
          <Flex align="center" justify="between" gap="2" mb="2">
            <Text size="1" weight="medium" color="amber">
              {t("hotword.quickList.suggestionsTitle", {
                count: suggestions.length,
              })}
            </Text>
            <Flex gap="1">
              <Button
                size="1"
                variant="soft"
                color="green"
                onClick={() => void onAcceptAll()}
              >
                <IconCheck size={12} />
                {t("hotword.tagCloud.acceptAll")}
              </Button>
              <Button
                size="1"
                variant="soft"
                color="gray"
                onClick={() => void onDismissAll()}
              >
                <IconX size={12} />
                {t("hotword.tagCloud.dismissAll")}
              </Button>
            </Flex>
          </Flex>
          <Flex gap="2" wrap="wrap">
            {suggestions.slice(0, 8).map((s) => (
              <Flex
                key={s.id}
                align="center"
                gap="1"
                px="2"
                py="1"
                className="rounded-md bg-[var(--gray-1)] border border-[var(--gray-4)]"
              >
                <Text size="1" weight="medium">
                  {s.target}
                </Text>
                <IconButton
                  size="1"
                  variant="ghost"
                  color="green"
                  onClick={() => void onAcceptSuggestion(s.id)}
                >
                  <IconCheck size={12} />
                </IconButton>
                <IconButton
                  size="1"
                  variant="ghost"
                  color="gray"
                  onClick={() => void onDismissSuggestion(s.id)}
                >
                  <IconX size={12} />
                </IconButton>
              </Flex>
            ))}
          </Flex>
        </Card>
      )}

      {/* 3-column inline editable list */}
      <Card
        shadow="sm"
        className="!p-0 overflow-hidden border border-[var(--gray-4)]"
      >
        <Flex
          align="center"
          gap="2"
          px="3"
          py="2"
          className="border-b border-[var(--gray-4)] bg-[var(--gray-2)]/70"
        >
          <Text
            size="1"
            weight="medium"
            color="gray"
            className="w-44 sm:w-52 px-2.5"
          >
            {t("hotword.quickList.termColumn")}
          </Text>
          <Text size="1" weight="medium" color="gray" className="flex-1 px-2.5">
            {t("hotword.quickList.aliasesColumn")}
          </Text>
          <span className="w-6" />
        </Flex>

        {loading && hotwords.length === 0 ? (
          <Flex align="center" justify="center" py="6">
            <Text size="2" color="gray">
              {t("hotword.quickList.loading")}
            </Text>
          </Flex>
        ) : filteredHotwords.length === 0 ? (
          <Flex align="center" justify="center" py="6">
            <Text size="2" color="gray">
              {searchQuery.trim()
                ? t("hotword.quickList.noSearchResults")
                : t("hotword.quickList.empty")}
            </Text>
          </Flex>
        ) : (
          <div className="max-h-[420px] overflow-y-auto">
            {filteredHotwords.map((hw) => (
              <QuickVocabularyRow
                key={hw.id}
                hotword={hw}
                onSave={onQuickUpdate}
                onDelete={onDelete}
                onAdvanceToAdd={() => addTargetRef.current?.focus()}
              />
            ))}
          </div>
        )}
      </Card>
    </Flex>
  );
};
