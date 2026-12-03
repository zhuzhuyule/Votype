import {
  Box,
  Button,
  Flex,
  Grid,
  IconButton,
  Select,
  Switch,
  Text,
  TextField,
} from "@radix-ui/themes";
import {
  IconCopy,
  IconKey,
  IconPlug,
  IconPlus,
  IconRefresh,
  IconTrash,
} from "@tabler/icons-react";
import React, { useCallback, useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { useSettings } from "../../../hooks/useSettings";
import { isComposingKeyEvent } from "../../../lib/utils/keyboard";
import { SettingsGroup } from "../../ui/SettingsGroup";
import { HistoryLimit } from "../HistoryLimit";
import { ModelUnloadTimeoutSetting } from "../ModelUnloadTimeout";
import { RecordingRetentionPeriodSelector } from "../RecordingRetentionPeriod";
import { TranslateToEnglish } from "../TranslateToEnglish";
import { VadBackendSelector } from "../VadBackendSelector";
import { LongFormChunking } from "../LongFormChunking";
import { LanguageDetection } from "../LanguageDetection";
import { FillerWordRemoval } from "../FillerWordRemoval";
import { DebugLogChannels } from "../debug/DebugLogChannels";
import { LogDirectory } from "../debug/LogDirectory";
import { LogLevelSelector } from "../debug/LogLevelSelector";
import { OfflineVadRealtimeInterval } from "../debug/OfflineVadRealtimeInterval";
import { OfflineVadRealtimeWindow } from "../debug/OfflineVadRealtimeWindow";
import { ReliablePaste } from "../debug/ReliablePaste";
import { WordCorrectionThreshold } from "../debug/WordCorrectionThreshold";
import {
  DEFAULT_PROXY_PARTS,
  PROXY_PROTOCOLS,
  type ProxyParts,
  type ProxyProtocol,
  buildProxyUrl,
  parseProxyUrl,
} from "./proxyUtils";

export {
  DEFAULT_PROXY_PARTS,
  PROXY_PROTOCOLS,
  type ProxyParts,
  type ProxyProtocol,
  buildProxyUrl,
  parseProxyUrl,
};

export const AdvancedSettings: React.FC = () => {
  const { t } = useTranslation();
  const { expertMode, settings, setProxySettings, updateSetting } =
    useSettings();

  const savedUrl = settings?.proxy_url ?? "";
  const initialParts = useMemo(
    () => parseProxyUrl(savedUrl) ?? DEFAULT_PROXY_PARTS,
    [savedUrl],
  );
  const [proxyParts, setProxyParts] = useState<ProxyParts>(initialParts);
  const [localApiKey, setLocalApiKey] = useState(
    settings?.openai_compatible_api_access_key ?? "",
  );
  const [localApiPortInput, setLocalApiPortInput] = useState(
    String(settings?.openai_compatible_api_port ?? 33178),
  );
  const [localApiBasePathInput, setLocalApiBasePathInput] = useState(
    settings?.openai_compatible_api_base_path ?? "/v1",
  );

  useEffect(() => {
    setProxyParts(parseProxyUrl(savedUrl) ?? DEFAULT_PROXY_PARTS);
  }, [savedUrl]);

  useEffect(() => {
    setLocalApiKey(settings?.openai_compatible_api_access_key ?? "");
  }, [settings?.openai_compatible_api_access_key]);

  useEffect(() => {
    setLocalApiPortInput(String(settings?.openai_compatible_api_port ?? 33178));
  }, [settings?.openai_compatible_api_port]);

  useEffect(() => {
    setLocalApiBasePathInput(
      settings?.openai_compatible_api_base_path ?? "/v1",
    );
  }, [settings?.openai_compatible_api_base_path]);

  const hasProxy = !!savedUrl;
  const [showProxy, setShowProxy] = useState(hasProxy);
  const [proxyTesting, setProxyTesting] = useState(false);
  const [proxyTested, setProxyTested] = useState(false);
  const [rawUrlInput, setRawUrlInput] = useState("");
  const [readingSystemProxy, setReadingSystemProxy] = useState(false);

  const handleUrlParse = useCallback(
    (urlText: string) => {
      const trimmed = urlText.trim();
      if (!trimmed) return;
      const parsed = parseProxyUrl(trimmed);
      if (parsed) {
        setProxyParts(parsed);
        toast.success(t("settings.advanced.proxy.urlParsed"));
      } else {
        toast.error(t("settings.advanced.proxy.invalidUrl"));
      }
    },
    [t],
  );

  const handleReadSystemProxy = useCallback(async () => {
    setReadingSystemProxy(true);
    try {
      const raw = await invoke<string | null>("get_system_proxy");
      if (!raw || !raw.trim()) {
        toast.info(t("settings.advanced.proxy.noSystemProxyFound"));
        return;
      }
      const parsed = parseProxyUrl(raw);
      if (!parsed) {
        toast.error(t("settings.advanced.proxy.invalidSystemProxy"));
        return;
      }
      setProxyParts(parsed);
      setShowProxy(true);
      const normalizedUrl = buildProxyUrl(parsed);
      setRawUrlInput(normalizedUrl);
      // Sync to settings and activate global proxy
      await setProxySettings(normalizedUrl, true);
      toast.success(
        t("settings.advanced.proxy.systemProxyDetected", {
          url: normalizedUrl,
        }),
      );
    } catch (err: any) {
      toast.error(
        t("settings.advanced.proxy.readSystemProxyFailed", {
          error: err?.message || String(err),
        }),
      );
    } finally {
      setReadingSystemProxy(false);
    }
  }, [setProxySettings, t]);

  const saveProxy = useCallback(() => {
    const url = buildProxyUrl(proxyParts);
    const globalEnabled = settings?.proxy_global_enabled ?? false;
    setProxySettings(url || null, globalEnabled);
  }, [proxyParts, settings?.proxy_global_enabled, setProxySettings]);

  const updatePart = <K extends keyof ProxyParts>(
    key: K,
    value: ProxyParts[K],
  ) => {
    setProxyParts((prev) => ({ ...prev, [key]: value }));
  };

  const proxyGlobalEnabled = settings?.proxy_global_enabled ?? false;
  const localApiEnabled = settings?.openai_compatible_api_enabled ?? false;
  const localApiPort = settings?.openai_compatible_api_port ?? 33178;
  const localApiAllowLan = settings?.openai_compatible_api_allow_lan ?? false;
  const localApiBasePath = settings?.openai_compatible_api_base_path ?? "/v1";
  const localApiUrl = `http://127.0.0.1:${localApiPort}${localApiBasePath}`;
  const lanApiHint = t("settings.advanced.localApi.lanUrlHint", {
    port: localApiPort,
    path: localApiBasePath,
  });

  const copyText = useCallback(
    async (value: string, label: string) => {
      try {
        await navigator.clipboard.writeText(value);
        toast.success(t("settings.advanced.localApi.copied", { label }));
      } catch (error) {
        console.error(`Failed to copy ${label}:`, error);
        toast.error(t("settings.advanced.localApi.copyFailed", { label }));
      }
    },
    [t],
  );

  const generateRandomApiKey = useCallback(() => {
    const bytes = new Uint8Array(18);
    crypto.getRandomValues(bytes);
    const generated =
      "votype-local-" +
      Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
    setLocalApiKey(generated);
    void updateSetting("openai_compatible_api_access_key", generated);
    toast.success(t("settings.advanced.localApi.keyGenerated"));
  }, [updateSetting, t]);

  return (
    <Flex direction="column" className="max-w-5xl w-full mx-auto space-y-8">
      <SettingsGroup title={t("settings.advanced.localApi.title")}>
        <Flex direction="column" gap="4" p="2">
          <Flex align="center" justify="between" gap="4">
            <Box>
              <Text size="2" weight="medium">
                {t("settings.advanced.localApi.enable")}
              </Text>
              <Text size="1" color="gray">
                {t("settings.advanced.localApi.enableDescription")}
              </Text>
            </Box>
            <Switch
              checked={localApiEnabled}
              onCheckedChange={(checked) => {
                void updateSetting("openai_compatible_api_enabled", !!checked);
              }}
            />
          </Flex>

          <Flex align="center" justify="between" gap="4">
            <Box>
              <Text size="2" weight="medium">
                {t("settings.advanced.localApi.allowLan")}
              </Text>
              <Text size="1" color="gray">
                {t("settings.advanced.localApi.allowLanDescription")}
              </Text>
            </Box>
            <Switch
              checked={localApiAllowLan}
              onCheckedChange={(checked) => {
                void updateSetting(
                  "openai_compatible_api_allow_lan",
                  !!checked,
                );
              }}
            />
          </Flex>

          <Grid columns="auto 1fr auto" gapX="4" gapY="3" align="center">
            <Text size="2" weight="medium" color="gray" className="text-right">
              {t("settings.advanced.localApi.port")}
            </Text>
            <TextField.Root
              value={localApiPortInput}
              onChange={(event) =>
                setLocalApiPortInput(event.target.value.replace(/\D/g, ""))
              }
              onBlur={() => {
                const parsed = Number(localApiPortInput);
                if (
                  Number.isInteger(parsed) &&
                  parsed > 0 &&
                  parsed !== (settings?.openai_compatible_api_port ?? 33178)
                ) {
                  void updateSetting("openai_compatible_api_port", parsed);
                }
              }}
              onKeyDown={(event) => {
                if (isComposingKeyEvent(event.nativeEvent)) return;
                if (event.key === "Enter") {
                  event.currentTarget.blur();
                }
              }}
              placeholder="33178"
            />
            <Text size="1" color="gray">
              {t("settings.advanced.localApi.restartToApply")}
            </Text>

            <Text size="2" weight="medium" color="gray" className="text-right">
              {t("settings.advanced.localApi.endpoint")}
            </Text>
            <TextField.Root
              value={localApiBasePathInput}
              onChange={(event) => setLocalApiBasePathInput(event.target.value)}
              onBlur={() => {
                const normalized = localApiBasePathInput.trim() || "/v1";
                if (
                  normalized !==
                  (settings?.openai_compatible_api_base_path ?? "/v1")
                ) {
                  void updateSetting(
                    "openai_compatible_api_base_path",
                    normalized,
                  );
                }
              }}
              onKeyDown={(event) => {
                if (isComposingKeyEvent(event.nativeEvent)) return;
                if (event.key === "Enter") {
                  event.currentTarget.blur();
                }
              }}
              placeholder="/v1"
            />
            <Text size="1" color="gray">
              {t("settings.advanced.localApi.restartToApply")}
            </Text>

            <Text size="2" weight="medium" color="gray" className="text-right">
              {t("settings.advanced.localApi.url")}
            </Text>
            <Text
              size="2"
              className="truncate rounded-lg border border-(--gray-a4) bg-(--gray-a2) px-3 py-2"
              title={localApiUrl}
            >
              {localApiUrl}
            </Text>
            <Button
              variant="soft"
              color="gray"
              onClick={() =>
                void copyText(localApiUrl, t("settings.advanced.localApi.url"))
              }
            >
              <IconCopy size={14} />
              {t("settings.advanced.localApi.copy")}
            </Button>

            <Text size="2" weight="medium" color="gray" className="text-right">
              {t("settings.advanced.localApi.accessKey")}
            </Text>
            <TextField.Root
              value={localApiKey}
              onChange={(event) => setLocalApiKey(event.target.value)}
              onBlur={() => {
                if (
                  localApiKey !==
                  (settings?.openai_compatible_api_access_key ?? "")
                ) {
                  void updateSetting(
                    "openai_compatible_api_access_key",
                    localApiKey,
                  );
                }
              }}
              onKeyDown={(event) => {
                if (isComposingKeyEvent(event.nativeEvent)) return;
                if (event.key === "Enter") {
                  event.currentTarget.blur();
                }
              }}
              placeholder="votype-local-..."
            >
              <TextField.Slot side="left">
                <IconKey size={14} />
              </TextField.Slot>
            </TextField.Root>
            <Flex gap="2">
              <Button
                variant="soft"
                color="gray"
                onClick={() =>
                  void copyText(
                    localApiKey,
                    t("settings.advanced.localApi.accessKey"),
                  )
                }
                disabled={!localApiKey.trim()}
              >
                <IconCopy size={14} />
                {t("settings.advanced.localApi.copy")}
              </Button>
              <Button
                variant="soft"
                color="gray"
                onClick={generateRandomApiKey}
              >
                <IconRefresh size={14} />
                {t("settings.advanced.localApi.random")}
              </Button>
            </Flex>
          </Grid>

          <Flex direction="column" gap="1">
            <Text size="1" color="gray">
              {t("settings.advanced.localApi.localAccess")}
              <span className="ml-1 font-mono">{localApiUrl}</span>
            </Text>
            {localApiAllowLan && (
              <Text size="1" color="gray">
                {t("settings.advanced.localApi.lanAccess")}
                <span className="ml-1 font-mono">{lanApiHint}</span>
              </Text>
            )}
            <Text size="1" color="gray">
              {t("settings.advanced.localApi.authHeader")}
              <span className="ml-1 font-mono">
                Authorization: Bearer{" "}
                {localApiKey || t("settings.advanced.localApi.keyPlaceholder")}
              </span>
            </Text>
          </Flex>
        </Flex>
      </SettingsGroup>

      {/* Transcription Optimization - Expert only */}
      {expertMode && (
        <SettingsGroup
          title={t("settings.advanced.groups.transcriptionOptimization")}
        >
          <TranslateToEnglish descriptionMode="inline" grouped={true} />
          <ModelUnloadTimeoutSetting descriptionMode="inline" grouped={true} />
          <VadBackendSelector descriptionMode="inline" grouped={true} />
          <LongFormChunking descriptionMode="inline" grouped={true} />
          <LanguageDetection descriptionMode="inline" grouped={true} />
          <FillerWordRemoval descriptionMode="inline" grouped={true} />
        </SettingsGroup>
      )}

      {/* Data Management - Expert only */}
      {expertMode && (
        <SettingsGroup title={t("settings.advanced.groups.dataManagement")}>
          <HistoryLimit descriptionMode="inline" grouped={true} />
          <RecordingRetentionPeriodSelector
            descriptionMode="inline"
            grouped={true}
          />
        </SettingsGroup>
      )}

      {/* Network / Proxy */}
      <SettingsGroup
        title={t("settings.advanced.groups.network", "Network")}
        noContent={!hasProxy && !showProxy}
        actions={
          <Flex gap="2" align="center">
            <Button
              size="1"
              variant="soft"
              color="gray"
              disabled={readingSystemProxy}
              onClick={handleReadSystemProxy}
            >
              <IconRefresh
                size={12}
                className={readingSystemProxy ? "animate-spin" : ""}
              />
              {readingSystemProxy
                ? t("settings.advanced.proxy.readingSystemProxy")
                : t("settings.advanced.proxy.readSystemProxy")}
            </Button>
            {!hasProxy && !showProxy && (
              <IconButton
                size="1"
                variant="ghost"
                color="gray"
                onClick={() => setShowProxy(true)}
                className="cursor-pointer"
                title={t("settings.advanced.proxy.add")}
              >
                <IconPlus />
              </IconButton>
            )}
          </Flex>
        }
      >
        {(hasProxy || showProxy) && (
          <Flex direction="column" gap="4" p="2">
            {/* Quick Proxy URL Import */}
            <Flex direction="column" gap="1" className="max-w-lg mb-1">
              <Text size="2" weight="medium" color="gray">
                {t("settings.advanced.proxy.quickImportLabel")}:
              </Text>
              <Flex gap="2" align="center">
                <TextField.Root
                  value={rawUrlInput}
                  onChange={(e) => setRawUrlInput(e.target.value)}
                  onPaste={(e) => {
                    const text = e.clipboardData.getData("text");
                    if (text) {
                      handleUrlParse(text);
                      setRawUrlInput(text.trim());
                    }
                  }}
                  onKeyDown={(e) => {
                    if (isComposingKeyEvent(e.nativeEvent)) return;
                    if (e.key === "Enter") {
                      handleUrlParse(rawUrlInput);
                    }
                  }}
                  placeholder={t(
                    "settings.advanced.proxy.quickImportPlaceholder",
                  )}
                  className="flex-1 font-mono text-xs"
                />
                <Button
                  variant="soft"
                  size="2"
                  disabled={!rawUrlInput.trim()}
                  onClick={() => handleUrlParse(rawUrlInput)}
                >
                  {t("settings.advanced.proxy.applyUrl")}
                </Button>
              </Flex>
            </Flex>
            <Grid
              columns="auto 1fr"
              gapX="4"
              gapY="2"
              align="center"
              className="max-w-lg"
            >
              {/* Protocol + Host */}
              <Text
                size="2"
                weight="medium"
                color="gray"
                className="text-right"
              >
                {t("settings.advanced.proxy.server", "Server")}:
              </Text>
              <Flex gap="2" align="center">
                <Select.Root
                  value={proxyParts.protocol}
                  onValueChange={(v) =>
                    updatePart("protocol", v as ProxyProtocol)
                  }
                >
                  <Select.Trigger
                    variant="surface"
                    className="w-[110px] shrink-0"
                  />
                  <Select.Content>
                    {PROXY_PROTOCOLS.map((p) => (
                      <Select.Item key={p} value={p}>
                        {p.toUpperCase()}
                      </Select.Item>
                    ))}
                  </Select.Content>
                </Select.Root>
                <TextField.Root
                  value={proxyParts.host}
                  onChange={(e) => updatePart("host", e.target.value)}
                  onKeyDown={(e) => {
                    if (isComposingKeyEvent(e.nativeEvent)) return;
                    if (e.key === "Enter") saveProxy();
                  }}
                  placeholder="127.0.0.1"
                  className="flex-1"
                />
                <Text size="2" color="gray">
                  :
                </Text>
                <TextField.Root
                  value={proxyParts.port}
                  onChange={(e) =>
                    updatePart("port", e.target.value.replace(/\D/g, ""))
                  }
                  onKeyDown={(e) => {
                    if (isComposingKeyEvent(e.nativeEvent)) return;
                    if (e.key === "Enter") saveProxy();
                  }}
                  placeholder="7890"
                  className="w-20 shrink-0"
                />
              </Flex>

              {/* Username */}
              <Text
                size="2"
                weight="medium"
                color="gray"
                className="text-right"
              >
                {t("settings.advanced.proxy.username", "Username")}:
              </Text>
              <TextField.Root
                value={proxyParts.username}
                onChange={(e) => updatePart("username", e.target.value)}
                onKeyDown={(e) => {
                  if (isComposingKeyEvent(e.nativeEvent)) return;
                  if (e.key === "Enter") saveProxy();
                }}
                placeholder={t(
                  "settings.advanced.proxy.usernamePlaceholder",
                  "Optional",
                )}
              />

              {/* Password */}
              <Text
                size="2"
                weight="medium"
                color="gray"
                className="text-right"
              >
                {t("settings.advanced.proxy.password", "Password")}:
              </Text>
              <TextField.Root
                type="password"
                value={proxyParts.password}
                onChange={(e) => updatePart("password", e.target.value)}
                onKeyDown={(e) => {
                  if (isComposingKeyEvent(e.nativeEvent)) return;
                  if (e.key === "Enter") saveProxy();
                }}
                placeholder={t(
                  "settings.advanced.proxy.passwordPlaceholder",
                  "Optional",
                )}
              />

              {/* Enable globally */}
              <Text
                size="2"
                weight="medium"
                color="gray"
                className="text-right"
              >
                {t("settings.advanced.proxy.enable", "Enable")}:
              </Text>
              <Flex align="center" gap="2" className="h-8">
                <Switch
                  size="1"
                  checked={settings?.proxy_global_enabled ?? false}
                  onCheckedChange={(checked: boolean) =>
                    setProxySettings(settings?.proxy_url ?? null, checked)
                  }
                />
                <Text size="1" color="gray" className="opacity-60">
                  {t(
                    "settings.advanced.proxy.globalHint",
                    "Apply to all providers by default",
                  )}
                </Text>
              </Flex>

              {/* Preview */}
              {proxyParts.host && (
                <>
                  <Text
                    size="2"
                    weight="medium"
                    color="gray"
                    className="text-right"
                  >
                    URL:
                  </Text>
                  <Text
                    size="1"
                    className="text-(--gray-9) truncate font-mono"
                    title={buildProxyUrl(proxyParts)}
                  >
                    {buildProxyUrl(proxyParts)}
                  </Text>
                </>
              )}
            </Grid>

            {/* Test & Save / Remove */}
            <Flex align="center" gap="3">
              <Button
                variant="soft"
                size="2"
                disabled={!proxyParts.host || proxyTesting}
                onClick={async () => {
                  setProxyTesting(true);
                  setProxyTested(false);
                  const url = buildProxyUrl(proxyParts);
                  try {
                    // Save first so backend can use it
                    await setProxySettings(
                      url || null,
                      settings?.proxy_global_enabled ?? false,
                    );
                    // Test by fetching a known URL through the proxy
                    const { invoke } = await import("@tauri-apps/api/core");
                    await invoke("test_proxy_connection", {
                      proxyUrl: url,
                    });
                    setProxyTested(true);
                    toast.success(
                      t(
                        "settings.advanced.proxy.testSuccess",
                        "Proxy connection successful",
                      ),
                    );
                  } catch (e) {
                    toast.error(
                      t(
                        "settings.advanced.proxy.testFailed",
                        "Proxy connection failed: {{error}}",
                        { error: String(e) },
                      ),
                    );
                  } finally {
                    setProxyTesting(false);
                  }
                }}
              >
                <IconPlug size={14} />
                {proxyTesting
                  ? t("common.loading", "Testing...")
                  : t("settings.advanced.proxy.testAndSave", "Test & Save")}
              </Button>
              <Button
                variant="ghost"
                size="2"
                color="red"
                onClick={() => {
                  setProxyParts({
                    protocol: "http",
                    host: "",
                    port: "",
                    username: "",
                    password: "",
                  });
                  setProxySettings(null, false);
                  setShowProxy(false);
                  setProxyTested(false);
                  toast.success(
                    t("settings.advanced.proxy.removed", "Proxy removed"),
                  );
                }}
              >
                <IconTrash size={14} />
                {t("settings.advanced.proxy.remove", "Remove")}
              </Button>
            </Flex>
          </Flex>
        )}
      </SettingsGroup>

      {/* Debug Options - Expert only */}
      {expertMode && (
        <SettingsGroup title={t("settings.advanced.groups.debug")}>
          <LogDirectory descriptionMode="inline" grouped={true} />
          <LogLevelSelector descriptionMode="inline" grouped={true} />
          <WordCorrectionThreshold descriptionMode="inline" grouped={true} />
          <OfflineVadRealtimeInterval descriptionMode="inline" grouped={true} />
          <OfflineVadRealtimeWindow descriptionMode="inline" grouped={true} />
          <ReliablePaste descriptionMode="inline" grouped={true} />
          <DebugLogChannels />
        </SettingsGroup>
      )}
    </Flex>
  );
};
