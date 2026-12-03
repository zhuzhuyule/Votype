import {
  AlertDialog,
  Badge,
  Box,
  Button,
  Dialog,
  Flex,
  Grid,
  IconButton,
  Popover,
  ScrollArea,
  Select,
  Switch,
  Text,
  TextField,
} from "@radix-ui/themes";
import {
  IconAlertTriangle,
  IconBolt,
  IconCheck,
  IconChevronDown,
  IconChevronUp,
  IconExternalLink,
  IconEye,
  IconEyeOff,
  IconPencil,
  IconPlugConnected,
  IconPlus,
  IconRefresh,
  IconRotate,
  IconSearch,
  IconTrash,
  IconUpload,
  IconX,
} from "@tabler/icons-react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import React, {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";

import { useSettings } from "../../../hooks/useSettings";
import type { KeyEntry, PostProcessProvider } from "../../../lib/types";
import { isComposingKeyEvent } from "../../../lib/utils/keyboard";
import type { PostProcessProviderState } from "../PostProcessingSettingsApi/usePostProcessProviderState";
import { AdvancedSettings } from "./AdvancedSettings";
import {
  matchRecommendedProviderIconKeys,
  PROVIDER_BRAND_ASSETS,
  PROVIDER_ICON_CATALOG,
  resolveProviderIconAsset,
} from "./providerBrandAssets";
import {
  detectProviderFromApiKey,
  PROVIDER_TEMPLATES,
  type ProviderTemplate,
  RECOMMENDED_PROVIDER_TEMPLATE_IDS,
} from "./providerTemplates";

// ─── Shared Provider Display Helpers ────────────────────────────────────────

const getProviderMeta = (providerId: string) => {
  switch (providerId) {
    case "openai":
      return { label: "OA", tone: "bg-emerald-500/15 text-emerald-700" };
    case "openrouter":
      return { label: "OR", tone: "bg-violet-500/15 text-violet-700" };
    case "anthropic":
      return { label: "AN", tone: "bg-amber-500/15 text-amber-700" };
    case "apple_intelligence":
      return { label: "AI", tone: "bg-slate-500/15 text-slate-700" };
    case "custom":
      return { label: "CU", tone: "bg-sky-500/15 text-sky-700" };
    default:
      return { label: "CP", tone: "bg-gray-500/15 text-gray-700" };
  }
};

const PROVIDER_FALLBACK_TONES = [
  "bg-rose-500/15 text-rose-700",
  "bg-orange-500/15 text-orange-700",
  "bg-amber-500/15 text-amber-700",
  "bg-lime-500/15 text-lime-700",
  "bg-emerald-500/15 text-emerald-700",
  "bg-teal-500/15 text-teal-700",
  "bg-cyan-500/15 text-cyan-700",
  "bg-sky-500/15 text-sky-700",
  "bg-blue-500/15 text-blue-700",
  "bg-indigo-500/15 text-indigo-700",
  "bg-violet-500/15 text-violet-700",
  "bg-fuchsia-500/15 text-fuchsia-700",
];

function getProviderFallbackMark(label: string, providerId: string) {
  const source = `${label} ${providerId}`.trim();
  const match = source.match(/[A-Za-z0-9\u4e00-\u9fff]/u);
  return (match?.[0] ?? "?").toUpperCase();
}

function getProviderFallbackTone(seed: string) {
  let hash = 0;
  for (const char of seed) {
    hash = (hash * 31 + char.charCodeAt(0)) >>> 0;
  }
  return PROVIDER_FALLBACK_TONES[hash % PROVIDER_FALLBACK_TONES.length];
}

export function isAcpProviderObject(
  provider: PostProcessProvider | undefined | null,
): boolean {
  if (!provider) return false;
  const format = provider.api_format as string | undefined;
  return format === "acp" || Boolean(provider.base_url?.startsWith("acp://"));
}

export function isAppleProviderObject(
  provider: PostProcessProvider | undefined | null,
): boolean {
  if (!provider) return false;
  return (
    provider.id === "apple_intelligence" ||
    Boolean(provider.base_url?.startsWith("apple-intelligence://"))
  );
}

export function formatProviderEndpoint(
  baseUrl: string | undefined | null,
  fallback = "",
): string {
  const trimmed = (baseUrl ?? "").trim();
  if (!trimmed) return fallback;
  if (trimmed.startsWith("acp://")) return trimmed;
  if (trimmed.startsWith("apple-intelligence://"))
    return "apple-intelligence://";
  try {
    return new URL(trimmed).host || trimmed;
  } catch {
    return trimmed;
  }
}

export function getProviderProtocolBadge(
  provider: PostProcessProvider | undefined | null,
  t: ReturnType<typeof useTranslation>["t"],
): { label: string; color: "gray" | "teal" | "amber" } {
  if (isAppleProviderObject(provider)) {
    return {
      label: t("settings.modelsWorkbench.engines.localBadge", "Local Offline"),
      color: "gray",
    };
  }
  if (isAcpProviderObject(provider)) {
    return {
      label: t("settings.modelsWorkbench.engines.acpBadge", "Local ACP"),
      color: "teal",
    };
  }
  if (provider?.api_format === "anthropic") {
    return {
      label: t(
        "settings.postProcessing.api.providers.apiFormats.anthropic",
        "Anthropic",
      ),
      color: "amber",
    };
  }
  return {
    label: t(
      "settings.postProcessing.api.providers.apiFormats.openAi",
      "OpenAI Compatible",
    ),
    color: "gray",
  };
}

export function providerHasConfiguredKey(
  providerId: string,
  apiKeys: Record<string, unknown> | undefined,
): boolean {
  const raw = apiKeys?.[providerId];
  if (Array.isArray(raw)) {
    return raw.some(
      (entry: { enabled?: boolean; key?: string }) =>
        entry?.enabled !== false && Boolean(entry?.key?.trim()),
    );
  }
  if (typeof raw === "string") {
    return Boolean(raw.trim());
  }
  return false;
}

function shouldShowMissingV1Warning(
  baseUrl: string,
  apiFormat: "open_ai" | "anthropic" | "acp",
): boolean {
  if (apiFormat !== "open_ai") return false;
  const trimmed = baseUrl.trim();
  if (!trimmed || trimmed.endsWith("#")) return false;
  if (
    trimmed.startsWith("acp://") ||
    trimmed.startsWith("apple-intelligence://")
  ) {
    return false;
  }
  try {
    const parsed = new URL(trimmed);
    const host = parsed.hostname.toLowerCase();
    if (host === "localhost" || host === "127.0.0.1" || host === "::1") {
      return false;
    }
    const pathname = parsed.pathname.replace(/\/+$/, "");
    // Already has a version segment such as /v1, /v2, /v3, /v4, /v1beta
    if (/\/v\d+[a-z0-9_-]*(\/|$)/i.test(pathname)) {
      return false;
    }
    // Well-known endpoints without version path (e.g., Perplexity, LongCat)
    if (
      host.includes("perplexity.ai") ||
      host.includes("longcat.chat") ||
      pathname.endsWith("/openai")
    ) {
      return false;
    }
    return true;
  } catch {
    return false;
  }
}

function matchProviderTemplate(
  providerId: string,
  baseUrl?: string,
): ProviderTemplate | undefined {
  const byId = PROVIDER_TEMPLATES.find((p) => p.id === providerId);
  if (byId) return byId;
  if (!baseUrl) return undefined;
  try {
    const host = new URL(baseUrl).host;
    return PROVIDER_TEMPLATES.find((p) => {
      try {
        return new URL(p.baseUrl).host === host;
      } catch {
        return false;
      }
    });
  } catch {
    return undefined;
  }
}

// ─── Provider Avatar ────────────────────────────────────────────────────────

export const ProviderAvatar: React.FC<{
  providerId: string;
  baseUrl: string;
  label?: string;
  large?: boolean;
  compact?: boolean;
  refreshToken?: number;
  overrideValue?: string | null;
}> = ({
  providerId,
  baseUrl,
  label = "",
  large = false,
  compact = false,
  refreshToken = 0,
  overrideValue = null,
}) => {
  const staticAssetUrl = PROVIDER_BRAND_ASSETS[providerId] ?? null;
  const [avatarUrl, setAvatarUrl] = useState<string | null>(staticAssetUrl);
  const meta = getProviderMeta(providerId);
  const fallbackMark = getProviderFallbackMark(label, providerId);
  const fallbackTone = getProviderFallbackTone(`${label}:${providerId}`);
  const frameClass = large
    ? "h-10 w-10 rounded-xl"
    : compact
      ? "h-4.5 w-4.5 rounded-sm"
      : "h-7 w-7 rounded-lg";

  useEffect(() => {
    const catalogKey = overrideValue?.startsWith("catalog:")
      ? overrideValue.slice(8)
      : null;

    if (catalogKey) {
      setAvatarUrl(resolveProviderIconAsset(catalogKey));
      return;
    }

    let cancelled = false;

    const trimmed = baseUrl.trim();
    if (!trimmed || trimmed.startsWith("apple-intelligence://")) {
      setAvatarUrl(staticAssetUrl ?? null);
      return;
    }

    invoke<string | null>("get_provider_avatar_path", {
      providerId,
    })
      .then((filePath) => {
        if (cancelled) return;
        setAvatarUrl(
          filePath
            ? convertFileSrc(filePath, "asset")
            : (staticAssetUrl ?? null),
        );
      })
      .catch(() => {
        if (!cancelled) {
          setAvatarUrl(staticAssetUrl ?? null);
        }
      });

    return () => {
      cancelled = true;
    };
  }, [providerId, baseUrl, staticAssetUrl, refreshToken, overrideValue]);

  if (avatarUrl) {
    return large ? (
      <Box
        className={`inline-flex! shrink-0 items-center justify-center ${frameClass} ${meta.tone}`}
      >
        <img
          src={avatarUrl}
          alt=""
          className="block h-6 w-6 shrink-0 object-contain"
          onError={() => setAvatarUrl(null)}
        />
      </Box>
    ) : (
      <Box
        className={`inline-flex! shrink-0 items-center justify-center bg-(--gray-a3) p-0.5 ${frameClass}`}
      >
        <img
          src={avatarUrl}
          alt=""
          className="block shrink-0 h-full w-full object-contain"
          onError={() => setAvatarUrl(null)}
        />
      </Box>
    );
  }

  return large ? (
    <Box
      className={`relative inline-flex! shrink-0 overflow-hidden text-center font-semibold ${frameClass} ${fallbackTone}`}
    >
      <span className="absolute inset-0 flex items-center justify-center text-lg leading-none!">
        {fallbackMark}
      </span>
    </Box>
  ) : (
    <Box
      className={`relative inline-flex! shrink-0 overflow-hidden text-center font-semibold ${frameClass} ${fallbackTone}`}
    >
      <span
        className={`absolute inset-0 flex items-center justify-center leading-none! ${compact ? "text-[10px]" : "text-[13px]"}`}
      >
        {fallbackMark}
      </span>
    </Box>
  );
};

// ─── Multi-Key List (with API Key Provider Sniffing) ────────────────────────

type ConnectionStatus = "idle" | "testing" | "success" | "error";

export interface ApiKeyListHandle {
  addKey: () => void;
  flushPendingEdit: () => Promise<void>;
}

const ApiKeyList = React.forwardRef<
  ApiKeyListHandle,
  {
    providerId: string;
    onKeysChanged?: () => void;
    onTestConnection?: () => Promise<{
      error?: string | null;
      result?: string;
    }>;
    onQuickSwitchProvider?: (
      targetProviderId: string,
      apiKey: string,
    ) => Promise<void>;
  }
>(
  (
    { providerId, onKeysChanged, onTestConnection, onQuickSwitchProvider },
    ref,
  ) => {
    const { getPostProcessApiKeys, setPostProcessApiKeys } = useSettings();
    const { t } = useTranslation();
    const [keys, setKeys] = useState<KeyEntry[]>([]);
    const [showKeys, setShowKeys] = useState<Record<number, boolean>>({});
    const [keyStatus, setKeyStatus] = useState<
      Record<number, { status: ConnectionStatus; message: string }>
    >({});
    const [editingIndex, setEditingIndex] = useState<number | null>(null);
    const [editSnapshot, setEditSnapshot] = useState<KeyEntry | null>(null);
    const [dismissedProviderId, setDismissedProviderId] = useState<
      string | null
    >(null);
    const loadedProviderRef = useRef<string | null>(null);
    const EMPTY_KEY_ENTRY: KeyEntry = { key: "", enabled: true, label: null };

    const currentEditingKey =
      editingIndex !== null ? (keys[editingIndex]?.key ?? "") : "";

    useEffect(() => {
      setDismissedProviderId(null);
    }, [editingIndex, providerId]);

    useEffect(() => {
      if (!currentEditingKey.trim()) {
        setDismissedProviderId(null);
      }
    }, [currentEditingKey]);

    const detectedMismatch = useMemo(() => {
      const trimmed = currentEditingKey.trim();
      if (!trimmed) return null;
      const detected = detectProviderFromApiKey(trimmed);
      if (
        !detected ||
        detected === providerId ||
        detected === dismissedProviderId
      ) {
        return null;
      }
      return detected;
    }, [currentEditingKey, dismissedProviderId, providerId]);

    const detectedMismatchLabel = useMemo(() => {
      if (!detectedMismatch) return "";
      const template = PROVIDER_TEMPLATES.find(
        (tpl) => tpl.id === detectedMismatch,
      );
      return template?.label || detectedMismatch.toUpperCase();
    }, [detectedMismatch]);

    const persist = useCallback(
      async (updated: KeyEntry[]) => {
        setKeys(updated);
        await setPostProcessApiKeys(providerId, updated);
        onKeysChanged?.();
      },
      [providerId, setPostProcessApiKeys, onKeysChanged],
    );

    // Cleanup empty/dirty keys before switching provider
    const cleanupEditingRef = useRef<() => void>(() => {});
    cleanupEditingRef.current = () => {
      if (editingIndex === null) return;
      const entry = keys[editingIndex];
      if (!entry) return;
      if (!entry.key.trim()) {
        if (editSnapshot?.key.trim()) {
          const restored = keys.map((k, i) =>
            i === editingIndex ? editSnapshot : k,
          );
          void persist(restored);
        } else {
          const cleaned = keys.filter((_, i) => i !== editingIndex);
          if (cleaned.length > 0) {
            void persist(cleaned);
          }
        }
      }
      setEditingIndex(null);
      setEditSnapshot(null);
    };

    // Load keys from backend when provider changes
    const getKeysRef = useRef(getPostProcessApiKeys);
    getKeysRef.current = getPostProcessApiKeys;
    useEffect(() => {
      if (!providerId) return;
      if (loadedProviderRef.current === providerId) return;
      cleanupEditingRef.current();

      let cancelled = false;
      loadedProviderRef.current = providerId;
      getKeysRef
        .current(providerId)
        .then((loaded) => {
          if (!cancelled && loadedProviderRef.current === providerId) {
            const normalizedKeys =
              loaded && loaded.length > 0 ? loaded : [EMPTY_KEY_ENTRY];
            setKeys(normalizedKeys);
            setShowKeys({});
            setKeyStatus({});
            const emptyIdx = normalizedKeys.findIndex((k) => !k.key.trim());
            if (emptyIdx >= 0) {
              setEditingIndex(emptyIdx);
              setEditSnapshot({ ...normalizedKeys[emptyIdx] });
            } else {
              setEditingIndex(null);
              setEditSnapshot(null);
            }
          }
        })
        .catch(() => {
          if (!cancelled) {
            setKeys([EMPTY_KEY_ENTRY]);
            setEditingIndex(0);
            setEditSnapshot({ ...EMPTY_KEY_ENTRY });
          }
        });
      return () => {
        cancelled = true;
        if (loadedProviderRef.current === providerId) {
          loadedProviderRef.current = null;
        }
      };
    }, [providerId]);

    const handleQuickSwitch = useCallback(
      async (targetProviderId: string, keyToSwitch: string) => {
        if (editingIndex !== null) {
          if (editSnapshot?.key.trim()) {
            const restored = keys.map((k, i) =>
              i === editingIndex ? editSnapshot : k,
            );
            await persist(restored);
          } else {
            const cleaned = keys.filter((_, i) => i !== editingIndex);
            if (cleaned.length > 0) {
              await persist(cleaned);
            }
          }
          setEditingIndex(null);
          setEditSnapshot(null);
        }
        if (onQuickSwitchProvider) {
          await onQuickSwitchProvider(targetProviderId, keyToSwitch.trim());
        }
      },
      [editingIndex, editSnapshot, keys, onQuickSwitchProvider, persist],
    );

    const handleAddKey = useCallback(() => {
      const newEntry: KeyEntry = { key: "", enabled: true, label: null };
      let base = keys;
      if (editingIndex !== null) {
        const current = keys[editingIndex];
        if (current && !current.key.trim()) {
          if (editSnapshot?.key.trim()) {
            base = keys.map((k, i) => (i === editingIndex ? editSnapshot : k));
          } else {
            base = keys.filter((_, i) => i !== editingIndex);
          }
        } else if (current) {
          void persist(keys);
        }
      }
      const updated = [...base, newEntry];
      setKeys(updated);
      setEditingIndex(updated.length - 1);
      setEditSnapshot({ ...newEntry });
    }, [keys, editingIndex, editSnapshot, persist]);

    const flushPendingEdit = useCallback(async () => {
      if (editingIndex === null) return;
      const entry = keys[editingIndex];
      if (!entry || !entry.key.trim()) return;
      const filtered = keys.filter(
        (k, i) =>
          i === editingIndex || k.key.trim() !== "" || keys.length === 1,
      );
      await persist(filtered);
      setEditingIndex(null);
      setEditSnapshot(null);
    }, [editingIndex, keys, persist]);

    React.useImperativeHandle(
      ref,
      () => ({ addKey: handleAddKey, flushPendingEdit }),
      [handleAddKey, flushPendingEdit],
    );

    const handleKeyChange = useCallback(
      (index: number, value: string) => {
        const updated = keys.map((k, i) =>
          i === index ? { ...k, key: value } : k,
        );
        setKeys(updated);
      },
      [keys],
    );

    const handleKeyBlur = useCallback(
      (index: number) => {
        const filtered = keys.filter(
          (k, i) => i === index || k.key.trim() !== "" || keys.length === 1,
        );
        void persist(filtered);
      },
      [keys, persist],
    );

    const handleLabelChange = useCallback(
      (index: number, value: string) => {
        const updated = keys.map((k, i) =>
          i === index ? { ...k, label: value || null } : k,
        );
        setKeys(updated);
      },
      [keys],
    );

    const handleToggle = useCallback(
      (index: number) => {
        const updated = keys.map((k, i) =>
          i === index ? { ...k, enabled: !k.enabled } : k,
        );
        void persist(updated);
      },
      [keys, persist],
    );

    const handleDelete = useCallback(
      (index: number) => {
        if (keys.length <= 1) {
          const cleared: KeyEntry = { key: "", enabled: true, label: null };
          void persist([cleared]);
          setEditingIndex(0);
          setEditSnapshot({ ...cleared });
          setKeyStatus({});
        } else {
          const updated = keys.filter((_, i) => i !== index);
          void persist(updated);
          setEditingIndex(null);
          setKeyStatus((prev) => {
            const next: typeof prev = {};
            for (const [k, v] of Object.entries(prev)) {
              const ki = Number(k);
              if (ki < index) next[ki] = v;
              else if (ki > index) next[ki - 1] = v;
            }
            return next;
          });
        }
      },
      [keys, persist],
    );

    const toggleShowKey = useCallback((index: number) => {
      setShowKeys((prev) => ({ ...prev, [index]: !prev[index] }));
    }, []);

    const maskKey = (key: string) => {
      if (!key) return "";
      if (key.length <= 8) return key.slice(0, 3) + "…";
      return key.slice(0, 6) + "…" + key.slice(-4);
    };

    const formatKeyDisplay = (entry: KeyEntry) => {
      const parts: string[] = [];
      if (entry.label) parts.push(entry.label);
      if (entry.key) parts.push(maskKey(entry.key));
      return parts.join(" · ") || "";
    };

    const handleTestKey = useCallback(
      async (index: number) => {
        if (!onTestConnection) return;
        const current = keyStatus[index];
        if (current?.status === "testing") return;

        await flushPendingEdit();
        setKeyStatus((prev) => ({
          ...prev,
          [index]: { status: "testing", message: "" },
        }));

        try {
          const res = await onTestConnection();
          if (res.error) {
            setKeyStatus((prev) => ({
              ...prev,
              [index]: { status: "error", message: res.error ?? "" },
            }));
            toast.error(res.error);
          } else {
            setKeyStatus((prev) => ({
              ...prev,
              [index]: { status: "success", message: res.result ?? "OK" },
            }));
            toast.success(
              t("settings.postProcessing.api.providers.api.testSuccess", {
                result: res.result ?? "OK",
              }),
            );
          }
        } catch (e) {
          const msg = String(e);
          setKeyStatus((prev) => ({
            ...prev,
            [index]: { status: "error", message: msg },
          }));
          toast.error(msg);
        }
      },
      [flushPendingEdit, onTestConnection, keyStatus, t],
    );

    const getDotProps = (index: number) => {
      const s = keyStatus[index]?.status ?? "idle";
      const msg = keyStatus[index]?.message ?? "";
      const color =
        s === "success"
          ? "bg-green-500"
          : s === "error"
            ? "bg-red-500"
            : s === "testing"
              ? "bg-yellow-500 animate-pulse"
              : "bg-(--gray-7)";
      const title =
        s === "success"
          ? msg || t("settings.postProcessing.api.providers.testSuccess")
          : s === "error"
            ? msg || t("settings.postProcessing.api.providers.testConnection")
            : s === "testing"
              ? t(
                  "settings.modelsWorkbench.provider.testingConnection",
                  "Testing…",
                )
              : t("settings.postProcessing.api.providers.testConnection");
      return { color, title };
    };

    const startEditing = (index: number) => {
      setEditSnapshot({ ...keys[index] });
      setEditingIndex(index);
    };

    const confirmEditing = (index: number) => {
      const entry = keys[index];
      if (!entry) return;

      if (!entry.key.trim()) {
        if (keys.length <= 1) {
          setEditingIndex(index);
          setEditSnapshot({ ...EMPTY_KEY_ENTRY });
          return;
        }

        const cleaned = keys.filter((_, i) => i !== index);
        void persist(cleaned);
        setEditingIndex(null);
        setEditSnapshot(null);
        return;
      }

      handleKeyBlur(index);
      setEditingIndex(null);
      setEditSnapshot(null);
    };

    const cancelEditing = (index: number) => {
      if (editSnapshot) {
        if (!editSnapshot.key.trim()) {
          if (keys.length <= 1) {
            setEditingIndex(index);
            setEditSnapshot({ ...EMPTY_KEY_ENTRY });
            return;
          }

          const cleaned = keys.filter((_, i) => i !== index);
          void persist(cleaned);
          setEditingIndex(null);
          setEditSnapshot(null);
          return;
        }
        const updated = keys.map((k, i) => (i === index ? editSnapshot : k));
        setKeys(updated);
      }
      setEditingIndex(null);
      setEditSnapshot(null);
    };

    if (keys.length === 0) {
      return (
        <Flex align="center" gap="3" className="h-8 min-w-0">
          <span className="shrink-0 h-2.5 w-2.5 rounded-full bg-(--gray-7)" />
          <Text size="2" className="flex-1 min-w-0 opacity-40">
            —
          </Text>
        </Flex>
      );
    }

    return (
      <Flex direction="column" gap="2">
        {keys.map((entry, index) => {
          const isEditing = editingIndex === index;
          const labelPlaceholder = entry.key ? maskKey(entry.key) : "Label";
          const dot = getDotProps(index);

          return (
            <Box key={index} className="w-full">
              <Flex align="center" gap="2" className="h-8">
                <button
                  type="button"
                  className={`shrink-0 h-2.5 w-2.5 rounded-full cursor-pointer transition-colors ${dot.color}`}
                  title={dot.title}
                  onClick={() => void handleTestKey(index)}
                />

                {isEditing ? (
                  <>
                    <TextField.Root
                      value={entry.label ?? ""}
                      onChange={(e) => handleLabelChange(index, e.target.value)}
                      onKeyDown={(e) => {
                        if (isComposingKeyEvent(e.nativeEvent)) return;
                        if (e.key === "Enter") confirmEditing(index);
                        else if (e.key === "Escape") cancelEditing(index);
                      }}
                      placeholder={labelPlaceholder}
                      className="w-24 shrink-0"
                    />
                    <TextField.Root
                      type={showKeys[index] ? "text" : "password"}
                      value={entry.key}
                      onChange={(e) => handleKeyChange(index, e.target.value)}
                      onKeyDown={(e) => {
                        if (isComposingKeyEvent(e.nativeEvent)) return;
                        if (e.key === "Enter") confirmEditing(index);
                        else if (e.key === "Escape") cancelEditing(index);
                      }}
                      placeholder="sk-..."
                      className="flex-1"
                      autoFocus
                    >
                      <TextField.Slot side="right">
                        <IconButton
                          size="1"
                          variant="ghost"
                          onClick={() => toggleShowKey(index)}
                          type="button"
                          color="gray"
                        >
                          {showKeys[index] ? (
                            <IconEyeOff height={14} width={14} />
                          ) : (
                            <IconEye height={14} width={14} />
                          )}
                        </IconButton>
                      </TextField.Slot>
                    </TextField.Root>
                    <Flex gap="2" className="ml-0.5 shrink-0">
                      <IconButton
                        size="2"
                        variant="ghost"
                        color="green"
                        onClick={() => confirmEditing(index)}
                        disabled={!entry.key.trim() && keys.length <= 1}
                        className="cursor-pointer"
                      >
                        <IconCheck size={16} />
                      </IconButton>
                      {editSnapshot?.key.trim() && (
                        <IconButton
                          size="2"
                          variant="ghost"
                          color="gray"
                          onClick={() => cancelEditing(index)}
                          className="cursor-pointer"
                        >
                          <IconX size={16} />
                        </IconButton>
                      )}
                      {(editSnapshot?.key.trim() || keys.length > 1) && (
                        <Popover.Root>
                          <Popover.Trigger>
                            <IconButton
                              size="2"
                              variant="ghost"
                              color="red"
                              className="cursor-pointer"
                            >
                              <IconTrash size={16} />
                            </IconButton>
                          </Popover.Trigger>
                          <Popover.Content size="1" side="bottom" align="end">
                            <Flex gap="2">
                              <Popover.Close>
                                <Button
                                  size="1"
                                  color="red"
                                  variant="soft"
                                  onClick={() => handleDelete(index)}
                                  className="cursor-pointer"
                                >
                                  {t("common.delete")}
                                </Button>
                              </Popover.Close>
                              <Popover.Close>
                                <Button
                                  size="1"
                                  variant="soft"
                                  color="gray"
                                  className="cursor-pointer"
                                >
                                  {t("common.cancel")}
                                </Button>
                              </Popover.Close>
                            </Flex>
                          </Popover.Content>
                        </Popover.Root>
                      )}
                    </Flex>
                  </>
                ) : (
                  <>
                    <Text
                      size="2"
                      className={`flex-1 min-w-0 truncate ${entry.enabled ? "text-(--gray-11)" : "text-(--gray-8) line-through"}`}
                      title={formatKeyDisplay(entry)}
                    >
                      {formatKeyDisplay(entry)}
                    </Text>
                    <Switch
                      size="1"
                      checked={entry.enabled}
                      onCheckedChange={() => handleToggle(index)}
                      className="shrink-0"
                    />
                    <IconButton
                      size="2"
                      variant="ghost"
                      color="gray"
                      onClick={() => startEditing(index)}
                      className="cursor-pointer shrink-0"
                    >
                      <IconPencil size={16} />
                    </IconButton>
                  </>
                )}
              </Flex>
              {isEditing && detectedMismatch && (
                <Box className="w-full mt-1.5 mb-1 p-2.5 rounded-lg border border-amber-500/30 bg-amber-500/10">
                  <Flex align="center" justify="between" gap="2" wrap="wrap">
                    <Flex align="center" gap="2" className="min-w-0">
                      <IconBolt size={16} className="text-amber-500 shrink-0" />
                      <Text
                        size="1"
                        className="text-amber-700 dark:text-amber-300 font-medium"
                      >
                        {t("settings.apiSettings.sniffing.detectedMismatch", {
                          provider: detectedMismatchLabel,
                        })}
                      </Text>
                    </Flex>
                    <Flex align="center" gap="2" className="shrink-0">
                      <Button
                        size="1"
                        variant="solid"
                        color="amber"
                        onClick={() =>
                          void handleQuickSwitch(
                            detectedMismatch,
                            currentEditingKey,
                          )
                        }
                        className="cursor-pointer"
                      >
                        <IconCheck size={12} />
                        {t("settings.apiSettings.sniffing.switchAndSave")}
                      </Button>
                      <IconButton
                        size="1"
                        variant="ghost"
                        color="gray"
                        onClick={() => {
                          if (detectedMismatch) {
                            setDismissedProviderId(detectedMismatch);
                          }
                        }}
                        title={t("settings.apiSettings.sniffing.ignore")}
                        className="cursor-pointer"
                      >
                        <IconX size={14} />
                      </IconButton>
                    </Flex>
                  </Flex>
                </Box>
              )}
            </Box>
          );
        })}
      </Flex>
    );
  },
);

// ─── Provider Template Picker Dialog ────────────────────────────────────────

export interface ProviderTemplatePickerDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onSelectTemplate: (template: ProviderTemplate) => Promise<void>;
  avatarRefreshToken: number;
}

export const ProviderTemplatePickerDialog: React.FC<
  ProviderTemplatePickerDialogProps
> = ({ open, onOpenChange, onSelectTemplate, avatarRefreshToken }) => {
  const { t } = useTranslation();
  const { settings } = useSettings();
  const [submittingId, setSubmittingId] = useState<string | null>(null);

  const groupedTemplates = useMemo(() => {
    const recommendedSet = new Set<string>(RECOMMENDED_PROVIDER_TEMPLATE_IDS);
    const recommendedOrder = new Map<string, number>(
      RECOMMENDED_PROVIDER_TEMPLATE_IDS.map((id, index) => [id, index]),
    );

    const templates = PROVIDER_TEMPLATES.filter((tpl) => tpl.id !== "custom");

    const recommended = templates
      .filter((tpl) => recommendedSet.has(tpl.id))
      .sort(
        (a, b) =>
          (recommendedOrder.get(a.id) ?? Infinity) -
          (recommendedOrder.get(b.id) ?? Infinity),
      );

    const local = templates.filter(
      (tpl) => !recommendedSet.has(tpl.id) && tpl.category === "Local",
    );

    const cloud = templates.filter(
      (tpl) => !recommendedSet.has(tpl.id) && tpl.category !== "Local",
    );

    return [
      {
        key: "recommended",
        label: t("settings.postProcessing.api.providers.group.recommended"),
        templates: recommended,
      },
      {
        key: "cloud",
        label: t("settings.postProcessing.api.providers.group.cloud"),
        templates: cloud,
      },
      {
        key: "local",
        label: t("settings.postProcessing.api.providers.group.local"),
        templates: local,
      },
    ].filter((g) => g.templates.length > 0);
  }, [t]);

  const customProviderTemplate = useMemo(
    () => PROVIDER_TEMPLATES.find((template) => template.id === "custom"),
    [],
  );

  const handleChoose = async (template: ProviderTemplate) => {
    if (submittingId) return;
    setSubmittingId(template.id);
    try {
      await onSelectTemplate(template);
    } finally {
      setSubmittingId(null);
    }
  };

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Content maxWidth="860px" className="p-0 overflow-hidden">
        <Flex
          align="center"
          justify="between"
          px="5"
          pt="5"
          pb="3"
          className="border-b border-(--gray-a4)"
        >
          <Dialog.Title mb="0">
            {t("settings.postProcessing.api.providers.add")}
          </Dialog.Title>
          <Button
            size="1"
            variant="soft"
            className="cursor-pointer"
            onClick={() =>
              customProviderTemplate &&
              void handleChoose(customProviderTemplate)
            }
            disabled={customProviderTemplate == null || submittingId !== null}
          >
            <IconPlus size={13} />
            {t("settings.postProcessing.api.providers.addCustom", "Add Custom")}
          </Button>
        </Flex>

        <ScrollArea
          scrollbars="vertical"
          type="hover"
          style={{ maxHeight: "66vh" }}
        >
          <Flex direction="column" gap="4" px="5" py="4">
            {groupedTemplates.map((group) => (
              <Box key={group.key}>
                <Text
                  size="1"
                  weight="bold"
                  className="mb-2! block text-(--gray-10)"
                >
                  {group.label}
                </Text>
                <Grid columns={{ initial: "2", sm: "3", lg: "4" }} gap="2">
                  {group.templates.map((template) => {
                    const hostText = formatProviderEndpoint(
                      template.baseUrl,
                      t(
                        "settings.modelsWorkbench.provider.customEndpointFallback",
                        "Custom endpoint",
                      ),
                    );
                    return (
                      <button
                        key={template.id}
                        type="button"
                        disabled={submittingId !== null}
                        onClick={() => void handleChoose(template)}
                        className="group w-full rounded-2xl border border-(--gray-a4) bg-[linear-gradient(180deg,rgba(255,255,255,0.94),rgba(248,248,250,0.92))] px-3 py-3 text-left shadow-[0_1px_2px_rgba(16,24,40,0.04)] transition-all duration-150 hover:border-(--accent-a6) hover:shadow-[0_6px_18px_rgba(16,24,40,0.08)] dark:bg-[linear-gradient(180deg,rgba(30,30,34,0.88),rgba(24,24,28,0.92))] cursor-pointer disabled:opacity-60"
                      >
                        <Flex align="center" gap="3" className="min-w-0">
                          <ProviderAvatar
                            providerId={template.id}
                            baseUrl={template.baseUrl}
                            label={template.label}
                            large
                            refreshToken={avatarRefreshToken}
                            overrideValue={
                              settings
                                ?.post_process_provider_avatar_overrides?.[
                                template.id
                              ] ?? null
                            }
                          />
                          <Flex
                            direction="column"
                            justify="between"
                            className="min-w-0 flex-1"
                            style={{ minHeight: 40 }}
                          >
                            <Text
                              size="2"
                              weight="medium"
                              className="block truncate text-(--gray-12)"
                              title={template.label}
                            >
                              {template.label}
                            </Text>
                            <Flex align="center" gap="1" className="min-w-0">
                              <Text
                                size="1"
                                color="gray"
                                className="block truncate leading-[1.2]"
                                title={hostText}
                              >
                                {hostText}
                              </Text>
                              {template.signupUrl && (
                                <IconExternalLink
                                  size={12}
                                  className="shrink-0 text-(--gray-8) opacity-0 transition-opacity group-hover:opacity-100 cursor-pointer"
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    void openUrl(template.signupUrl!);
                                  }}
                                />
                              )}
                            </Flex>
                          </Flex>
                        </Flex>
                      </button>
                    );
                  })}
                </Grid>
              </Box>
            ))}
          </Flex>
        </ScrollArea>
      </Dialog.Content>
    </Dialog.Root>
  );
};

// ─── Provider Configuration Dialog ──────────────────────────────────────────

export interface ProviderConfigDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  providerState: PostProcessProviderState;
  isFetchingModels: boolean;
  avatarRefreshToken: number;
  onAvatarUpdated: () => void;
  onOpenAddModel: () => void;
  onProviderQuickSwitched?: (targetProviderId: string) => void;
  onDeleteProvider: (providerId: string) => Promise<void>;
}

export const ProviderConfigDialog: React.FC<ProviderConfigDialogProps> = ({
  open,
  onOpenChange,
  providerState: state,
  isFetchingModels,
  avatarRefreshToken,
  onAvatarUpdated,
  onOpenAddModel,
  onProviderQuickSwitched,
  onDeleteProvider,
}) => {
  const { t } = useTranslation();
  const {
    settings,
    updateCustomProvider,
    addCustomProvider,
    refreshSettings,
    getPostProcessApiKeys,
    setPostProcessApiKeys,
    setProviderUseProxy,
  } = useSettings();

  const apiKeyListRef = useRef<ApiKeyListHandle>(null);
  const [localBaseUrl, setLocalBaseUrl] = useState(state.baseUrl);
  const [editingBaseUrl, setEditingBaseUrl] = useState(false);
  const [editingName, setEditingName] = useState("");
  const [showAvatarPicker, setShowAvatarPicker] = useState(false);
  const [avatarUrlInput, setAvatarUrlInput] = useState("");
  const [avatarSearch, setAvatarSearch] = useState("");
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [isTestingConnection, setIsTestingConnection] = useState(false);
  const [showDeleteConfirm, setShowDeleteConfirm] = useState(false);

  const selectedProvider = state.selectedProvider;
  const selectedProviderId = state.selectedProviderId;
  const selectedProviderLabel = selectedProvider?.label ?? "";
  const isAcpProvider =
    state.apiFormat === "acp" || isAcpProviderObject(selectedProvider);
  const isAppleProvider =
    state.isAppleProvider || isAppleProviderObject(selectedProvider);

  const selectedProviderAvatarOverride =
    settings?.post_process_provider_avatar_overrides?.[selectedProviderId] ??
    null;

  const hasGlobalProxy = Boolean(settings?.proxy_url?.trim());
  const useProxy = selectedProvider?.use_proxy ?? true;

  const canEditApiFormat = !isAppleProvider;

  // Sync local inputs when switching provider or re-opening dialog
  useEffect(() => {
    if (!open) return;
    setLocalBaseUrl(state.baseUrl);
    setEditingBaseUrl(!state.baseUrl.trim() && !isAppleProvider);
    setEditingName(selectedProviderLabel);
    setShowAdvanced(false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedProviderId, open]);

  const recommendedAvatarKeys = useMemo(() => {
    const matched = matchRecommendedProviderIconKeys({
      providerId: selectedProviderId,
      label: selectedProvider?.label ?? "",
      baseUrl: selectedProvider?.base_url ?? "",
    });
    return matched.length > 0
      ? matched
      : PROVIDER_ICON_CATALOG.slice(0, 6).map((entry) => entry.key);
  }, [selectedProvider?.base_url, selectedProvider?.label, selectedProviderId]);

  const filteredIconCatalog = useMemo(() => {
    const query = avatarSearch.trim().toLowerCase();
    if (!query) return PROVIDER_ICON_CATALOG;
    return PROVIDER_ICON_CATALOG.filter(
      (entry) =>
        entry.label.toLowerCase().includes(query) ||
        entry.key.toLowerCase().includes(query) ||
        entry.keywords.some((keyword) => keyword.toLowerCase().includes(query)),
    );
  }, [avatarSearch]);

  const orderedIconCatalog = useMemo(() => {
    const recommendedSet = new Set(recommendedAvatarKeys);
    return [...filteredIconCatalog].sort((a, b) => {
      const aRecommended = recommendedSet.has(a.key) ? 1 : 0;
      const bRecommended = recommendedSet.has(b.key) ? 1 : 0;
      if (aRecommended !== bRecommended) {
        return bRecommended - aRecommended;
      }
      return a.label.localeCompare(b.label);
    });
  }, [filteredIconCatalog, recommendedAvatarKeys]);

  const handleNameBlur = async () => {
    if (!selectedProviderId) return;
    if (editingName.trim() && editingName.trim() !== selectedProviderLabel) {
      await updateCustomProvider({
        providerId: selectedProviderId,
        label: editingName.trim(),
      });
    } else {
      setEditingName(selectedProviderLabel);
    }
  };

  const commitBaseUrlIfChanged = useCallback(async () => {
    if (!selectedProviderId || isAppleProvider) return;
    const trimmed = localBaseUrl.trim();
    if (trimmed && trimmed !== state.baseUrl) {
      await state.handleBaseUrlChange(trimmed);
    }
    setEditingBaseUrl(false);
  }, [isAppleProvider, localBaseUrl, selectedProviderId, state]);

  const handleQuickSwitchProvider = useCallback(
    async (targetProviderId: string, apiKey: string) => {
      let effectiveProviderId = targetProviderId;
      const exists = state.providers.some((p) => p.id === targetProviderId);
      if (!exists) {
        const template = PROVIDER_TEMPLATES.find(
          (tpl) => tpl.id === targetProviderId,
        );
        if (template) {
          const created = await addCustomProvider({
            id: template.id !== "custom" ? template.id : undefined,
            label: template.label,
            baseUrl: template.baseUrl,
            modelsEndpoint: template.modelsEndpoint,
            apiFormat: template.apiFormat,
          });
          if (created?.id) {
            effectiveProviderId = created.id;
          }
        }
      }

      const existingKeys = await getPostProcessApiKeys(effectiveProviderId);
      const cleanKey = apiKey.trim();
      const hasKey = existingKeys.some((k) => k.key.trim() === cleanKey);
      let updatedKeys = existingKeys.filter((k) => k.key.trim().length > 0);
      if (!hasKey) {
        updatedKeys = [
          { key: cleanKey, enabled: true, label: null },
          ...updatedKeys,
        ];
      }
      await setPostProcessApiKeys(effectiveProviderId, updatedKeys);
      await state.handleProviderSelect(effectiveProviderId);
      onProviderQuickSwitched?.(effectiveProviderId);

      const targetLabel =
        state.providers.find((p) => p.id === effectiveProviderId)?.label ||
        PROVIDER_TEMPLATES.find((tpl) => tpl.id === effectiveProviderId)
          ?.label ||
        effectiveProviderId;

      toast.success(
        t("settings.apiSettings.sniffing.switchedAndSaved", {
          provider: targetLabel,
        }),
      );
    },
    [
      addCustomProvider,
      getPostProcessApiKeys,
      onProviderQuickSwitched,
      setPostProcessApiKeys,
      state,
      t,
    ],
  );

  const syncProviderAvatarState = async () => {
    await refreshSettings();
    onAvatarUpdated();
  };

  const handleApplyCatalogAvatar = async (iconKey: string) => {
    if (!selectedProviderId) return;
    await invoke("set_provider_avatar_icon_key", {
      providerId: selectedProviderId,
      iconKey,
    });
    await syncProviderAvatarState();
    toast.success(
      t(
        "settings.modelsWorkbench.provider.iconUpdated",
        "Provider icon updated",
      ),
    );
  };

  const handleSelectProviderAvatar = async () => {
    if (!selectedProviderId) return;
    const selected = await openFileDialog({
      multiple: false,
      filters: [
        {
          name: "Images",
          extensions: ["png", "jpg", "jpeg", "webp", "svg", "ico"],
        },
      ],
    });
    if (!selected || Array.isArray(selected)) return;
    await invoke("set_provider_avatar_from_path", {
      providerId: selectedProviderId,
      sourcePath: selected,
    });
    await syncProviderAvatarState();
    toast.success(
      t(
        "settings.modelsWorkbench.provider.iconUpdated",
        "Provider icon updated",
      ),
    );
  };

  const handleApplyProviderAvatarUrl = async () => {
    if (!selectedProviderId || !avatarUrlInput.trim()) return;
    await invoke("set_provider_avatar_from_url", {
      providerId: selectedProviderId,
      imageUrl: avatarUrlInput.trim(),
    });
    setAvatarUrlInput("");
    await syncProviderAvatarState();
    toast.success(
      t(
        "settings.modelsWorkbench.provider.iconUpdated",
        "Provider icon updated",
      ),
    );
  };

  const handleRefetchProviderAvatar = async () => {
    if (!selectedProviderId) return;
    const result = await invoke<string | null>("refresh_provider_avatar", {
      providerId: selectedProviderId,
    });
    await syncProviderAvatarState();
    if (result) {
      toast.success(
        t(
          "settings.modelsWorkbench.provider.iconRefreshed",
          "Provider icon refreshed",
        ),
      );
      return;
    }
    toast.warning(
      t(
        "settings.modelsWorkbench.provider.iconNotFound",
        "No site icon found for this provider",
      ),
    );
  };

  const handleResetProviderAvatar = async () => {
    if (!selectedProviderId) return;
    await invoke("reset_provider_avatar", {
      providerId: selectedProviderId,
    });
    await syncProviderAvatarState();
    toast.success(
      t("settings.modelsWorkbench.provider.iconReset", "Provider icon reset"),
    );
  };

  const handleTestConnectionClick = async () => {
    if (!selectedProviderId || isTestingConnection) return;
    setIsTestingConnection(true);
    try {
      await commitBaseUrlIfChanged();
      await apiKeyListRef.current?.flushPendingEdit();
      const error = await state.testConnection();
      if (error) {
        toast.error(
          t("settings.postProcessing.api.providers.testFailed", { error }),
        );
      } else {
        toast.success(t("settings.postProcessing.api.providers.testSuccess"));
      }
    } finally {
      setIsTestingConnection(false);
    }
  };

  const handleOpenAddModelFromDialog = async () => {
    await commitBaseUrlIfChanged();
    await apiKeyListRef.current?.flushPendingEdit();
    onOpenChange(false);
    onOpenAddModel();
  };

  const matchedTemplate = useMemo(
    () => matchProviderTemplate(selectedProviderId, selectedProvider?.base_url),
    [selectedProvider?.base_url, selectedProviderId],
  );

  const showV1Warning =
    !isAcpProvider &&
    !isAppleProvider &&
    shouldShowMissingV1Warning(localBaseUrl, state.apiFormat);

  if (!selectedProvider) {
    return null;
  }

  return (
    <>
      <Dialog.Root open={open} onOpenChange={onOpenChange}>
        <Dialog.Content maxWidth="620px" className="p-0 overflow-hidden">
          {/* Header */}
          <Box className="px-5 pt-5 pb-3 border-b border-(--gray-a4)">
            <Flex align="center" justify="between" gap="3">
              <Box>
                <Dialog.Title mb="0">
                  {t(
                    "settings.modelsWorkbench.provider.configDialogTitle",
                    "Configure Provider",
                  )}
                </Dialog.Title>
                <Dialog.Description size="1" color="gray" mt="1">
                  {t(
                    "settings.modelsWorkbench.provider.configDialogDescription",
                    "Manage endpoint, API format, credentials, and network options.",
                  )}
                </Dialog.Description>
              </Box>
              <Badge
                size="1"
                variant="soft"
                color={getProviderProtocolBadge(selectedProvider, t).color}
                radius="full"
                className="shrink-0"
              >
                {getProviderProtocolBadge(selectedProvider, t).label}
              </Badge>
            </Flex>
          </Box>

          {/* Body */}
          <ScrollArea
            scrollbars="vertical"
            type="hover"
            style={{ maxHeight: "65vh" }}
          >
            <Flex direction="column" gap="4" px="5" py="4">
              {/* Identity Row: Avatar + Name + Signup link */}
              <Flex align="center" gap="3" wrap="wrap">
                <button
                  type="button"
                  onClick={() => setShowAvatarPicker(true)}
                  className="cursor-pointer rounded-xl transition-transform hover:scale-[1.03] shrink-0"
                  title={t(
                    "settings.modelsWorkbench.provider.changeIcon",
                    "Change Icon",
                  )}
                >
                  <ProviderAvatar
                    providerId={selectedProviderId}
                    baseUrl={selectedProvider.base_url}
                    label={selectedProvider.label}
                    large
                    refreshToken={avatarRefreshToken}
                    overrideValue={selectedProviderAvatarOverride}
                  />
                </button>

                <TextField.Root
                  value={editingName}
                  onChange={(e) => setEditingName(e.target.value)}
                  onBlur={() => void handleNameBlur()}
                  onKeyDown={(e) => {
                    if (isComposingKeyEvent(e.nativeEvent)) return;
                    if (e.key === "Enter") {
                      e.currentTarget.blur();
                    } else if (e.key === "Escape") {
                      setEditingName(selectedProviderLabel);
                      e.currentTarget.blur();
                    }
                  }}
                  placeholder={t(
                    "settings.postProcessing.api.provider.namePlaceholder",
                  )}
                  className="flex-1 min-w-[180px] font-medium"
                />

                {!isAcpProvider &&
                  !isAppleProvider &&
                  matchedTemplate?.signupUrl && (
                    <Text
                      size="1"
                      className="inline-flex shrink-0 cursor-pointer items-center gap-0.5 text-(--accent-11) hover:underline"
                      onClick={() => void openUrl(matchedTemplate.signupUrl!)}
                    >
                      {t(
                        "settings.postProcessing.api.providers.fields.getApiKey",
                      )}
                      <IconExternalLink size={12} />
                    </Text>
                  )}
              </Flex>

              {isAppleProvider ? (
                <Box className="rounded-xl border border-(--gray-a4) bg-(--gray-a2) px-3.5 py-3">
                  <Text size="2" color="gray" className="leading-relaxed">
                    {t(
                      "settings.modelsWorkbench.provider.appleReadyHint",
                      "Apple Intelligence runs on-device. No API key or proxy required.",
                    )}
                  </Text>
                </Box>
              ) : (
                <Grid columns="auto 1fr" gapX="4" gapY="3" align="center">
                  {/* Base URL / CLI Target */}
                  <Text
                    size="2"
                    weight="medium"
                    color="gray"
                    className="text-right select-none"
                  >
                    {isAcpProvider
                      ? t(
                          "settings.modelsWorkbench.provider.acpTargetLabel",
                          "CLI Target",
                        )
                      : t(
                          "settings.postProcessing.api.providers.fields.baseUrl",
                        )}
                    :
                  </Text>
                  <Flex direction="column" gap="1" className="min-w-0">
                    {(() => {
                      const defaultUrl = matchedTemplate?.baseUrl ?? "";
                      const isDiffFromDefault =
                        !!defaultUrl && localBaseUrl !== defaultUrl;
                      const isDiffFromSaved = localBaseUrl !== state.baseUrl;

                      const saveBaseUrl = () => {
                        void commitBaseUrlIfChanged();
                      };
                      const cancelBaseUrl = () => {
                        setLocalBaseUrl(state.baseUrl);
                        setEditingBaseUrl(false);
                      };
                      const resetBaseUrl = () => {
                        setLocalBaseUrl(defaultUrl);
                        void state.handleBaseUrlChange(defaultUrl);
                        setEditingBaseUrl(false);
                      };

                      return (
                        <Flex align="center" gap="2" className="h-8 min-w-0">
                          {editingBaseUrl ? (
                            <TextField.Root
                              value={localBaseUrl}
                              onChange={(e) => setLocalBaseUrl(e.target.value)}
                              onKeyDown={(e) => {
                                if (isComposingKeyEvent(e.nativeEvent)) return;
                                if (e.key === "Enter") saveBaseUrl();
                                else if (e.key === "Escape") cancelBaseUrl();
                              }}
                              placeholder={
                                isAcpProvider
                                  ? t(
                                      "settings.modelsWorkbench.provider.acpTargetPlaceholder",
                                      "e.g. acp://agy, acp://opencode, or acp://gemini",
                                    )
                                  : "https://api.openai.com/v1"
                              }
                              className="flex-1"
                              autoFocus
                            />
                          ) : (
                            <Text
                              size="2"
                              className="flex-1 min-w-0 truncate text-(--gray-11) leading-8 font-mono text-[13px]"
                              title={localBaseUrl}
                            >
                              {localBaseUrl || (
                                <span className="opacity-40">—</span>
                              )}
                            </Text>
                          )}
                          <Flex gap="2" className="shrink-0">
                            {editingBaseUrl ? (
                              <>
                                <IconButton
                                  size="2"
                                  variant="ghost"
                                  color="green"
                                  onClick={saveBaseUrl}
                                  disabled={!isDiffFromSaved}
                                  className="cursor-pointer"
                                >
                                  <IconCheck size={16} />
                                </IconButton>
                                <IconButton
                                  size="2"
                                  variant="ghost"
                                  color="gray"
                                  onClick={cancelBaseUrl}
                                  disabled={!isDiffFromSaved}
                                  className="cursor-pointer"
                                >
                                  <IconX size={16} />
                                </IconButton>
                                {!isAcpProvider && isDiffFromDefault && (
                                  <IconButton
                                    size="2"
                                    variant="ghost"
                                    color="orange"
                                    onClick={resetBaseUrl}
                                    title={t(
                                      "settings.postProcessing.api.providers.resetUrl",
                                    )}
                                    className="cursor-pointer"
                                  >
                                    <IconRotate size={16} />
                                  </IconButton>
                                )}
                              </>
                            ) : (
                              <IconButton
                                size="2"
                                variant="ghost"
                                color="gray"
                                onClick={() => setEditingBaseUrl(true)}
                                className="cursor-pointer"
                              >
                                <IconPencil size={16} />
                              </IconButton>
                            )}
                          </Flex>
                        </Flex>
                      );
                    })()}

                    {showV1Warning && (
                      <Flex
                        align="center"
                        gap="2"
                        className="text-amber-600 dark:text-amber-400"
                      >
                        <IconAlertTriangle size={13} className="shrink-0" />
                        <Text size="1">
                          {t(
                            "settings.postProcessing.api.providers.fields.v1MissingWarning",
                          )}
                        </Text>
                      </Flex>
                    )}
                  </Flex>

                  {/* API Format */}
                  {canEditApiFormat && (
                    <>
                      <Text
                        size="2"
                        weight="medium"
                        color="gray"
                        className="text-right select-none"
                      >
                        {t(
                          "settings.postProcessing.api.providers.fields.apiFormat",
                        )}
                        :
                      </Text>
                      <Flex align="center" gap="2" className="h-8">
                        <Select.Root
                          value={state.apiFormat}
                          onValueChange={(value) =>
                            void state.handleApiFormatChange(
                              value as "open_ai" | "anthropic" | "acp",
                            )
                          }
                          disabled={state.isApiFormatUpdating}
                        >
                          <Select.Trigger />
                          <Select.Content>
                            <Select.Item value="open_ai">
                              {t(
                                "settings.postProcessing.api.providers.apiFormats.openAi",
                              )}
                            </Select.Item>
                            <Select.Item value="anthropic">
                              {t(
                                "settings.postProcessing.api.providers.apiFormats.anthropic",
                              )}
                            </Select.Item>
                            <Select.Item value="acp">
                              {t(
                                "settings.postProcessing.api.providers.apiFormats.acp",
                              )}
                            </Select.Item>
                          </Select.Content>
                        </Select.Root>
                      </Flex>
                    </>
                  )}

                  {/* ACP Ready Hint OR Cloud API Keys */}
                  {isAcpProvider ? (
                    <>
                      <Box />
                      <Box className="rounded-lg border border-(--gray-a4) bg-(--gray-a2) px-3 py-2.5">
                        <Text size="1" color="gray" className="leading-relaxed">
                          {t(
                            "settings.modelsWorkbench.provider.acpReadyHint",
                            "Local ACP reuses your installed CLI session automatically. No API key or proxy required.",
                          )}
                        </Text>
                      </Box>
                    </>
                  ) : (
                    <>
                      <Text
                        size="2"
                        weight="medium"
                        color="gray"
                        className="self-start text-right select-none h-8 leading-8"
                      >
                        {t(
                          "settings.postProcessing.api.providers.fields.apiKey",
                        )}
                        :
                      </Text>
                      <Flex direction="column" gap="2" className="min-w-0">
                        <ApiKeyList
                          ref={apiKeyListRef}
                          providerId={selectedProviderId}
                          onKeysChanged={() => {
                            void state.handleRefreshModels();
                          }}
                          onTestConnection={async () => {
                            const error = await state.testConnection();
                            return { error: error ?? null, result: "OK" };
                          }}
                          onQuickSwitchProvider={handleQuickSwitchProvider}
                        />
                        <Flex align="center" gap="2" wrap="wrap">
                          <Button
                            size="1"
                            variant="outline"
                            color="gray"
                            onClick={() => apiKeyListRef.current?.addKey()}
                            className="cursor-pointer"
                          >
                            <IconPlus size={13} />
                            {t(
                              "settings.postProcessing.api.providers.fields.addKey",
                              "Add Key",
                            )}
                          </Button>
                          <Button
                            size="1"
                            variant="soft"
                            color="gray"
                            onClick={() => void handleTestConnectionClick()}
                            disabled={isTestingConnection}
                            className="cursor-pointer"
                          >
                            <IconPlugConnected size={13} />
                            {isTestingConnection
                              ? t(
                                  "settings.modelsWorkbench.provider.testingConnection",
                                  "Testing…",
                                )
                              : t(
                                  "settings.postProcessing.api.providers.testConnection",
                                )}
                          </Button>
                        </Flex>
                      </Flex>

                      {/* Proxy Toggle (Cloud only) */}
                      <Text
                        size="2"
                        weight="medium"
                        color="gray"
                        className="text-right select-none"
                      >
                        {t(
                          "settings.postProcessing.api.providers.proxy.useProxy",
                        )}
                        :
                      </Text>
                      <Flex align="center" gap="2" className="min-h-8">
                        <Switch
                          size="1"
                          checked={hasGlobalProxy ? useProxy : false}
                          disabled={!hasGlobalProxy}
                          onCheckedChange={(checked) =>
                            void setProviderUseProxy(
                              selectedProviderId,
                              checked,
                            )
                          }
                        />
                        {!hasGlobalProxy && (
                          <Text size="1" color="gray">
                            {t(
                              "settings.postProcessing.api.providers.proxy.noGlobalProxy",
                            )}
                          </Text>
                        )}
                      </Flex>
                    </>
                  )}
                </Grid>
              )}

              {/* ACP Quick Sync Row */}
              {isAcpProvider && (
                <Flex align="center" gap="2" className="pl-[2px]">
                  <Button
                    size="1"
                    variant="outline"
                    color="gray"
                    onClick={() => state.handleRefreshModels()}
                    disabled={isFetchingModels}
                    className="cursor-pointer"
                  >
                    <IconRefresh
                      size={13}
                      className={isFetchingModels ? "animate-spin" : ""}
                    />
                    {t(
                      "settings.postProcessing.api.model.refreshModels",
                      "Refresh models",
                    )}
                  </Button>
                  <Button
                    size="1"
                    variant="soft"
                    color="gray"
                    onClick={() => void handleTestConnectionClick()}
                    disabled={isTestingConnection}
                    className="cursor-pointer"
                  >
                    <IconPlugConnected size={13} />
                    {isTestingConnection
                      ? t(
                          "settings.modelsWorkbench.provider.testingConnection",
                          "Testing…",
                        )
                      : t(
                          "settings.postProcessing.api.providers.testConnection",
                        )}
                  </Button>
                </Flex>
              )}

              {/* Collapsible Advanced Settings (Cloud only — hidden for ACP & Apple) */}
              {!isAcpProvider && !isAppleProvider && (
                <Box className="border-t border-(--gray-a4) pt-3">
                  <button
                    type="button"
                    onClick={() => setShowAdvanced((v) => !v)}
                    className="inline-flex items-center gap-1 text-xs font-medium text-(--gray-10) hover:text-(--gray-12) transition-colors cursor-pointer"
                  >
                    {showAdvanced ? (
                      <IconChevronUp size={14} />
                    ) : (
                      <IconChevronDown size={14} />
                    )}
                    {t(
                      "settings.postProcessing.api.providers.advancedSettings",
                    )}
                  </button>
                  {showAdvanced && (
                    <Flex direction="column" gap="3" className="mt-3">
                      <AdvancedSettings
                        modelsEndpoint={state.modelsEndpoint}
                        onModelsEndpointChange={
                          state.handleModelsEndpointChange
                        }
                        providerId={selectedProviderId}
                      />
                      <Text size="1" color="gray">
                        {t(
                          "settings.modelsWorkbench.provider.customHeadersHint",
                          "Per-model custom headers and sampling parameters can be configured by editing each model card.",
                        )}
                      </Text>
                    </Flex>
                  )}
                </Box>
              )}
            </Flex>
          </ScrollArea>

          {/* Footer */}
          <Flex
            align="center"
            justify="between"
            px="5"
            py="3"
            className="border-t border-(--gray-a4) bg-(--gray-a2)/40"
          >
            <Button
              size="2"
              variant="ghost"
              color="red"
              onClick={() => setShowDeleteConfirm(true)}
              className="cursor-pointer"
            >
              <IconTrash size={14} />
              {t("settings.postProcessing.api.provider.deleteAction")}
            </Button>

            <Flex align="center" gap="2">
              <Button
                size="2"
                variant="soft"
                onClick={() => void handleOpenAddModelFromDialog()}
                className="cursor-pointer"
              >
                <IconPlus size={14} />
                {t("settings.postProcessing.models.selectModel.addButton")}
              </Button>
              <Button
                size="2"
                variant="solid"
                onClick={async () => {
                  await commitBaseUrlIfChanged();
                  await apiKeyListRef.current?.flushPendingEdit();
                  onOpenChange(false);
                }}
                className="cursor-pointer"
              >
                {t("common.done", "Done")}
              </Button>
            </Flex>
          </Flex>
        </Dialog.Content>
      </Dialog.Root>

      {/* Avatar Picker Dialog */}
      <Dialog.Root open={showAvatarPicker} onOpenChange={setShowAvatarPicker}>
        <Dialog.Content maxWidth="720px" className="max-h-[82vh]">
          <Dialog.Title>
            {t(
              "settings.modelsWorkbench.provider.changeIconTitle",
              "Change Provider Icon",
            )}
          </Dialog.Title>
          <Box className="mt-3 space-y-4">
            <Flex
              align="center"
              justify="between"
              gap="4"
              className="rounded-xl border border-(--gray-a4) bg-(--gray-a2) px-3 py-2.5"
            >
              <Flex align="center" gap="3" className="min-w-0">
                <ProviderAvatar
                  providerId={selectedProviderId}
                  baseUrl={selectedProvider.base_url}
                  label={selectedProvider.label}
                  large
                  refreshToken={avatarRefreshToken}
                  overrideValue={selectedProviderAvatarOverride}
                />
                <Box className="min-w-0">
                  <Text size="2" weight="medium" className="truncate block">
                    {selectedProvider.label}
                  </Text>
                  <Text size="1" color="gray" className="truncate block">
                    {formatProviderEndpoint(
                      selectedProvider.base_url,
                      t(
                        "settings.modelsWorkbench.provider.customEndpointFallback",
                        "Custom endpoint",
                      ),
                    )}
                  </Text>
                </Box>
              </Flex>
              <Box className="w-[220px] max-w-full">
                <TextField.Root
                  value={avatarSearch}
                  onChange={(e) => setAvatarSearch(e.target.value)}
                  placeholder={t(
                    "settings.modelsWorkbench.provider.searchIconsPlaceholder",
                    "Search icons",
                  )}
                >
                  <TextField.Slot side="left">
                    <IconSearch size={14} />
                  </TextField.Slot>
                </TextField.Root>
              </Box>
            </Flex>

            <Box>
              <Text size="1" weight="bold" color="gray">
                {t(
                  "settings.modelsWorkbench.provider.iconLibraryLabel",
                  "Icon Library",
                )}
              </Text>
              <ScrollArea
                scrollbars="vertical"
                className="mt-2 max-h-[240px] -mr-5"
              >
                <Box className="flex! flex-wrap gap-3! pr-5">
                  {orderedIconCatalog.map((entry) => (
                    <Button
                      variant="outline"
                      key={entry.key}
                      onClick={() => void handleApplyCatalogAvatar(entry.key)}
                      className="cursor-pointer"
                    >
                      <img
                        src={entry.asset}
                        alt=""
                        className="h-7 w-7 shrink-0 object-contain"
                      />
                    </Button>
                  ))}
                </Box>
              </ScrollArea>
            </Box>

            <Box className="rounded-xl border border-(--gray-a4) bg-(--gray-a2) px-3 py-3">
              <Text size="1" weight="bold" color="gray">
                {t(
                  "settings.modelsWorkbench.provider.customIconSource",
                  "Custom Source",
                )}
              </Text>
              <Flex direction="column" gap="3" className="mt-2.5">
                <Flex gap="2" align="center">
                  <TextField.Root
                    value={avatarUrlInput}
                    onChange={(e) => setAvatarUrlInput(e.target.value)}
                    placeholder="https://example.com/logo.png"
                    className="flex-1"
                  />
                  <Button
                    variant="soft"
                    onClick={() => void handleApplyProviderAvatarUrl()}
                    disabled={!avatarUrlInput.trim()}
                    className="cursor-pointer"
                  >
                    {t(
                      "settings.modelsWorkbench.provider.applyAction",
                      "Apply",
                    )}
                  </Button>
                </Flex>

                <Flex gap="2" wrap="wrap">
                  <Button
                    variant="soft"
                    color="gray"
                    onClick={() => void handleSelectProviderAvatar()}
                    className="cursor-pointer"
                  >
                    <IconUpload size={14} />
                    {t(
                      "settings.modelsWorkbench.provider.uploadAction",
                      "Upload",
                    )}
                  </Button>
                  <Button
                    variant="soft"
                    color="gray"
                    onClick={() => void handleRefetchProviderAvatar()}
                    className="cursor-pointer"
                  >
                    <IconRefresh size={14} />
                    {t(
                      "settings.modelsWorkbench.provider.refetchAction",
                      "Refetch",
                    )}
                  </Button>
                  <Button
                    variant="soft"
                    color="gray"
                    onClick={() => void handleResetProviderAvatar()}
                    className="cursor-pointer"
                  >
                    <IconX size={14} />
                    {t(
                      "settings.modelsWorkbench.provider.resetAction",
                      "Reset",
                    )}
                  </Button>
                </Flex>
              </Flex>
            </Box>
          </Box>
        </Dialog.Content>
      </Dialog.Root>

      {/* Delete Confirmation AlertDialog */}
      <AlertDialog.Root
        open={showDeleteConfirm}
        onOpenChange={setShowDeleteConfirm}
      >
        <AlertDialog.Content maxWidth="440px">
          <AlertDialog.Title>
            {t("settings.postProcessing.api.provider.deleteTitle")}
          </AlertDialog.Title>
          <AlertDialog.Description size="2">
            {t("settings.postProcessing.api.provider.deleteConfirmation", {
              name: selectedProviderLabel,
            })}
          </AlertDialog.Description>
          <Flex gap="3" mt="4" justify="end">
            <AlertDialog.Cancel>
              <Button variant="soft" color="gray" className="cursor-pointer">
                {t("common.cancel")}
              </Button>
            </AlertDialog.Cancel>
            <AlertDialog.Action>
              <Button
                color="red"
                className="cursor-pointer"
                onClick={async () => {
                  const targetId = selectedProviderId;
                  setShowDeleteConfirm(false);
                  onOpenChange(false);
                  await onDeleteProvider(targetId);
                }}
              >
                {t("common.delete")}
              </Button>
            </AlertDialog.Action>
          </Flex>
        </AlertDialog.Content>
      </AlertDialog.Root>
    </>
  );
};
