import type {
  AppSettings,
  BootstrapState,
  ContactsFetchOutcome,
  CustomModelInput,
  DictationEventPayload,
  GatewayStatus,
  HardwareRecommendation,
  HistoryEntry,
  HotwordBatchImportResult,
  HotwordImportItem,
  HotwordRecord,
  ImportTranscribeOutcome,
  KeyboardLayoutInfo,
  LearningOverview,
  LegacyImportReport,
  ModelCapabilities,
  ModelDownloadEvent,
  PendingRecovery,
  PerAppRule,
  PermissionStatus,
  PopupEditPayload,
  ProviderConfig,
  ProviderTestOutcome,
  RedactVocabPreview,
  RemoteRecordStatus,
  ResolvedModelEntry,
  ReviewSession,
  ShortcutStatus,
  SummarySnapshot,
  UpdateCheckOutcome,
  UsageAnalytics,
} from "./types";

const isTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

async function callBackend<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauri()) throw new Error("TAURI_UNAVAILABLE");
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(cmd, args);
}

async function invokeOr<T>(
  cmd: string,
  fallback: T | (() => T),
  args?: Record<string, unknown>
): Promise<T> {
  try {
    return await callBackend<T>(cmd, args);
  } catch {
    return typeof fallback === "function" ? (fallback as () => T)() : fallback;
  }
}

async function invokeNoop(cmd: string, args?: Record<string, unknown>): Promise<void> {
  if (!isTauri()) return;
  try {
    await callBackend<void>(cmd, args);
  } catch {
    // browser/headless preview no-op
  }
}

async function listenEvent<T>(name: string, cb: (payload: T) => void): Promise<() => void> {
  if (!isTauri()) return () => {};
  const { listen } = await import("@tauri-apps/api/event");
  return listen<T>(name, (e) => cb(e.payload));
}

const caps = (over: Partial<ModelCapabilities> = {}): ModelCapabilities => ({
  supportsStreaming: true,
  supportsIntentTags: false,
  adaptiveThink: false,
  multiTask: false,
  localOnly: true,
  handlesRoutingNatively: false,
  languages: ["zh", "en"],
  ...over,
});

const demoModel = (
  id: string,
  displayName: string,
  providerId: string,
  role: "asr" | "llm",
  runtime: string,
  tier: string,
  description: string,
  installed: boolean,
  capOver?: Partial<ModelCapabilities>
): ResolvedModelEntry => {
  const c = caps(capOver);
  return {
    descriptor: { id, displayName, providerId, role, runtime, tier, description, artifact: null, capabilities: c },
    installed,
    resolvedPath: null,
    sharedFromLegacy: installed && runtime.startsWith("local_"),
    skipCloudPreRouter: c.handlesRoutingNatively,
  };
};

const DEMO_SETTINGS: AppSettings = {
  workbenchMode: "simple",
  theme: "light",
  capsuleEffect: "aurora_ribbon",
  capsuleTheme: "light",
  capsuleAnchor: "cursor",
  closeDestroysWebview: true,
  activeAsrModelId: "sensevoice-small-q8",
  activeLlmModelId: "sayit-polish-1.7b-q5",
  polishEnabled: true,
  multiModelCompareIds: ["sayit-polish-1.7b-q5", "apple-intelligence-ondevice"],
  activationMode: "smart",
  dictateShortcut: "option+space",
  rewriteShortcut: "option+shift+space",
  assistantShortcut: "option+shift+a",
  popupEditShortcut: "option+shift+e",
  pasteLastShortcut: "control+shift+v",
  openWorkbenchShortcut: "option+command+v",
  mouseShakeOrbEnabled: true,
  mouseShakeSensitivity: 1.0,
  ibeamRapidClickEnabled: true,
  ibeamRapidClickCount: 3,
  preferredMicDevice: null,
  clamshellMicDevice: null,
  airpodsModeEnabled: false,
  muteMediaWhileRecording: false,
  mediaAudioPolicy: "off",
  longFormChunkingEnabled: true,
  audioAutoEnhanceEnabled: true,
  prerollEnabled: true,
  soundFeedbackEnabled: true,
  soundTheme: "crisp",
  soundVolume: 0.75,
  recordingRetentionDays: 30,
  historyLimit: 25000,
  autoStopSilenceMs: 0,
  pasteMethod: "clipboard",
  insertBlacklistApps: [],
  clipboardRestorePolicy: "restore",
  holdThresholdMs: 220,
  autostartEnabled: false,
  startHidden: false,
  sidecarIdleTimeoutSecs: 300,
  remoteRecordEnabled: false,
  remoteRecordPort: 33179,
  lengthRoutingEnabled: false,
  lengthRoutingThresholdChars: 80,
  longTextLlmModelId: null,
  asrLanguage: "auto",
  preferredLanguages: ["zh", "en"],
  autoDetectLanguage: true,
  singleHotkeyMultiIntentEnabled: false,
  quickTranslateTargetLang: "off",
  uiLanguage: "zh",
  customModels: [],
  privacyRedactionEnabled: true,
  screenVocabEnabled: true,
  visionOcrFallbackEnabled: true,
  learningProfilesEnabled: true,
  globalSelectionRewriteEnabled: true,
  autoRewriteOnSelection: false,
  providers: [
    {
      id: "openai",
      label: "OpenAI Compatible",
      baseUrl: "https://api.openai.com/v1",
      apiFormat: "open_ai",
      modelsEndpoint: "/models",
      supportsStructuredOutput: true,
      customHeaders: {},
    },
  ],
  apiKeys: {},
  prompts: [
    {
      id: "default_polish",
      name: "智能润色（忠实去口癖）",
      description: "清除口语停顿与重复，补全准确标点，保持原意不扩写。",
      prompt: "忠实润色口述内容，保持原意。",
      outputMode: "polish",
      enabled: true,
      modelId: null,
    },
  ],
  activePromptId: "default_polish",
  perAppRules: [
    {
      id: "dev",
      name: "代码编辑器与终端",
      apps: ["Cursor", "Ghostty", "iTerm2", "Xcode"],
      reviewPolicy: "never",
      promptId: "default_polish",
      translateToEnglish: false,
      disableSelectionClipboardFallback: true,
    },
  ],
  openaiApi: { enabled: false, host: "127.0.0.1", port: 33178, basePath: "/v1", allowLan: false, accessKey: "" },
};

const DEMO_BOOTSTRAP: BootstrapState = {
  version: "2.0.0",
  settings: DEMO_SETTINGS,
  models: [
    demoModel("sensevoice-small-q8", "SenseVoice Small（中英日韩粤）", "local_asr", "asr", "local_asr_gguf", "local-fast", "极速离线 GGUF 语音识别。", true, { supportsStreaming: false }),
    demoModel("apple-speech-live", "Apple Speech（macOS 原生流式）", "apple_speech", "asr", "apple_speech", "system-native", "原生端侧实时流式识别。", true),
    demoModel("sayit-polish-1.7b-q5", "SayIt-Polish 1.7B（轻量极速）", "local_llm", "llm", "local_llm_gguf", "local-fast", "Metal 前缀 KV 预热 + 推测解码。", true, { supportsIntentTags: true, adaptiveThink: true, multiTask: true, handlesRoutingNatively: true }),
    demoModel("apple-intelligence-ondevice", "Apple Intelligence（系统原生）", "apple_intelligence", "llm", "apple_intelligence", "system-native", "macOS 系统端侧基础模型。", true, { multiTask: true, handlesRoutingNatively: true }),
    demoModel("openai::default", "OpenAI Compatible（在线平级模型）", "openai", "llm", "online_llm", "cloud", "在线平级模型。", true, { localOnly: false }),
  ],
  historyCount: 2,
  hotwordsCount: 2,
  dailyVocabCount: 12,
  legacyAvailable: true,
  dataDir: "~/Library/Application Support/com.votype.app",
  rssMib: 28.0,
  shortcutStatus: {
    dictateShortcut: "option+space",
    dictateRegistered: true,
    dictateError: null,
    rewriteShortcut: "option+shift+space",
    rewriteRegistered: true,
    popupEditShortcut: "option+shift+e",
    popupEditRegistered: true,
    assistantShortcut: "option+shift+a",
    assistantRegistered: true,
    pasteLastShortcut: "control+shift+v",
    pasteLastRegistered: true,
    openWorkbenchShortcut: "option+command+v",
    openWorkbenchRegistered: true,
    activationMode: "smart",
  },
  dictationPhase: "idle",
  permissions: { microphone: "granted", microphoneGranted: true, accessibilityGranted: true, isDevMode: true, executablePath: "dev", signingHint: null },
  gatewayStatus: { running: false, bindUrl: null, error: null },
};

const DEMO_HISTORY: HistoryEntry[] = [
  {
    id: 1,
    legacyId: null,
    fileName: "votype-demo-1.flac",
    timestamp: Math.floor(Date.now() / 1000) - 180,
    saved: false,
    title: "架构评审听写",
    transcriptionText: "嗯那个今天下午三点我们在三号会议室评审一下语音流式转写和金属推理延迟",
    postProcessedText: "今天下午三点，我们在三号会议室评审语音流式转写和金属推理延迟。",
    postProcessModel: "sayit-polish-1.7b-q5",
    asrModel: "sensevoice-small-q8",
    language: "zh",
    durationMs: 3800,
    transcriptionMs: 112,
    appName: "Cursor",
    windowTitle: "Votype — Cursor",
    status: "completed",
  },
];

export const desktopApi = {
  bootstrap: () => invokeOr<BootstrapState>("get_bootstrap_state", () => structuredClone(DEMO_BOOTSTRAP)),
  saveSettings: (patch: AppSettings) => invokeOr<AppSettings>("update_settings", patch, { patch }),
  getShortcutStatus: () => invokeOr<ShortcutStatus>("get_shortcut_status", DEMO_BOOTSTRAP.shortcutStatus),
  setShortcutRecordingMode: (active: boolean) => invokeNoop("set_shortcut_recording_mode", { active }),
  listenShortcutCaptureEvents: (
    cb: (ev: { kind: "modifier_down" | "modifier_tap" | "commit" | "cancel"; shortcut: string | null; modifier: string | null; activeModifiers: string[] }) => void
  ) => listenEvent("shortcut-capture-event", cb),
  toggleDictation: () => invokeNoop("toggle_dictation"),
  getPermissionStatus: () => invokeOr<PermissionStatus>("get_permission_status", DEMO_BOOTSTRAP.permissions),
  requestMacosPermission: (kind: "microphone" | "accessibility") =>
    invokeOr<PermissionStatus>("request_macos_permission", DEMO_BOOTSTRAP.permissions, { kind }),
  openMacosPrivacy: (pane: "microphone" | "accessibility") => invokeNoop("open_macos_privacy_settings", { pane }),
  listAudioInputDevices: () => invokeOr<string[]>("list_audio_input_devices", []),
  triggerScreenAssistant: () => invokeNoop("trigger_screen_assistant"),
  pasteLastDictation: () => invokeOr<boolean>("paste_last_dictation", false),
  quickInsertText: (text: string) =>
    invokeOr<{ pasted: boolean; targetApp: string | null; fallbackCopied: boolean }>(
      "quick_insert_text_to_previous_app",
      { pasted: true, targetApp: "Cursor", fallbackCopied: false },
      { text }
    ),
  downloadModel: (modelId: string, preferMirror: "china" | "global") =>
    callBackend<string>("download_model", { modelId, preferMirror }),
  listenModelDownload: (cb: (ev: ModelDownloadEvent) => void) => listenEvent("model-download-progress", cb),
  upsertProvider: (provider: ProviderConfig, apiKey?: string) =>
    callBackend<AppSettings>("upsert_provider", { provider, apiKey: apiKey ?? null }),
  deleteProvider: (providerId: string) => callBackend<AppSettings>("delete_provider", { providerId }),
  testProvider: (providerId: string, overrideKey?: string) =>
    callBackend<ProviderTestOutcome>("test_provider", { providerId, overrideKey: overrideKey ?? null }),
  updateLocalApiKey: (accessKey: string) => callBackend<GatewayStatus>("update_local_api_key", { accessKey }),
  getGatewayStatus: () => invokeOr<GatewayStatus>("get_gateway_status", DEMO_BOOTSTRAP.gatewayStatus),
  getPopupEditState: () => invokeOr<PopupEditPayload | null>("get_popup_edit_state", null),
  openPopupEditManual: (sourceText: string, polishedText: string, originApp?: string) =>
    invokeNoop("open_popup_edit_manual", { sourceText, polishedText, originApp: originApp ?? null }),
  popupApplyRewriteInstruction: (instruction: string, currentText: string) =>
    callBackend<PopupEditPayload>("popup_apply_rewrite_instruction", { instruction, currentText }),
  popupToggleVoiceInstruction: (stop: boolean, currentText: string) =>
    callBackend<PopupEditPayload>("popup_toggle_voice_instruction", { stop, currentText }),
  popupConfirmInsert: (finalText: string) => callBackend<boolean>("popup_confirm_insert", { finalText }),
  popupCancelEdit: () => invokeNoop("popup_cancel_edit"),
  popupResizeWindow: (desiredWidth: number, desiredHeight: number) =>
    invokeNoop("popup_resize_window", { desiredWidth, desiredHeight }),
  listenPopupEditUpdates: (cb: (payload: PopupEditPayload) => void) => listenEvent("popup-edit-update", cb),
  listenDictationEvents: (cb: (payload: DictationEventPayload) => void) => listenEvent("dictation-state", cb),
  onLearningFeedback: (cb: (notice: string) => void) => listenEvent("learning-feedback", cb),
  onSettingsChanged: (cb: (settings: AppSettings) => void) => listenEvent("settings-changed", cb),
  onMicLevel: (cb: (rms: number) => void) => listenEvent("mic-level", cb),
  startMicMonitor: (deviceName?: string | null) => invokeNoop("start_mic_monitor", { deviceName: deviceName ?? null }),
  stopMicMonitor: () => invokeNoop("stop_mic_monitor"),
  listHistory: (query?: string, opts?: { startTs?: number; endTs?: number; limit?: number }) =>
    invokeOr<HistoryEntry[]>(
      "list_history",
      () => {
        const q = query?.trim().toLowerCase() ?? "";
        return DEMO_HISTORY.filter(
          (h) =>
            (opts?.startTs == null || h.timestamp >= opts.startTs) &&
            (opts?.endTs == null || h.timestamp <= opts.endTs) &&
            (!q || `${h.transcriptionText}${h.postProcessedText ?? ""}${h.appName ?? ""}`.toLowerCase().includes(q))
        );
      },
      { limit: opts?.limit ?? 50, query: query || null, startTs: opts?.startTs ?? null, endTs: opts?.endTs ?? null }
    ),
  listHotwords: () =>
    invokeOr<HotwordRecord[]>("list_hotwords", [
      { id: 1, target: "Votype", originals: ["vo type"], category: "brand", confidence: 0.95, useCount: 18, status: "active", source: "manual", forceReplace: true },
    ], { limit: 100 }),
  getLearningOverview: () =>
    invokeOr<LearningOverview>("get_learning_overview", { sampleCount: 1, rules: [], profiles: [] }),
  confirmProfile: (appScope: string) => invokeNoop("confirm_profile", { appScope }),
  previewRedaction: (appName: string, windowTitle: string, selectionText: string, bodyText: string) =>
    invokeOr<RedactVocabPreview>(
      "preview_redaction_and_screen_vocab",
      () => ({
        redactedText: bodyText.replace(/sk-[A-Za-z0-9_-]{16,}/g, "[已脱敏密钥]").replace(/1[3-9]\d{9}/g, "[已脱敏手机号]"),
        screenVocab: { englishTerms: ["Kubernetes"], chineseTerms: ["架构评审纪要"], allTerms: ["Kubernetes", "架构评审纪要"] },
        preferenceContext: "",
      }),
      { appName, windowTitle, selectionText, bodyText }
    ),
  openReview: (sourceText: string, primaryOutput: string, secondaryOutput?: string) =>
    invokeOr<ReviewSession>(
      "open_review_session",
      () => ({
        historyId: null,
        sourceText,
        activeText: primaryOutput,
        candidates: [
          { modelId: "sayit-polish-1.7b-q5", modelLabel: "SayIt-Polish 1.7B（本地 Metal）", outputText: primaryOutput, latencyMs: 100, diffChunks: [{ kind: "equal", text: primaryOutput }] },
          { modelId: "apple-intelligence-ondevice", modelLabel: "Apple Intelligence（系统原生）", outputText: secondaryOutput ?? primaryOutput, latencyMs: 215, diffChunks: [{ kind: "equal", text: secondaryOutput ?? primaryOutput }] },
        ],
        rewriteTurns: [],
      }),
      { input: { historyId: null, sourceText, primaryOutput, secondaryOutput: secondaryOutput ?? null } }
    ),
  applyReviewRewrite: (instruction: string, revisedText: string) =>
    invokeOr<ReviewSession | null>("apply_review_voice_rewrite", null, { instruction, revisedText }),
  runLegacyImport: () =>
    invokeOr<LegacyImportReport>("run_legacy_import", {
      sourceDir: "~/Library/Application Support/com.votype.app",
      targetDir: "~/Library/Application Support/com.votype.app",
      historyInserted: 0, historyTotalAfter: 0, hotwordsInserted: 0, hotwordsTotalAfter: 0,
      correctionsInserted: 0, correctionsTotalAfter: 0, dailyVocabInserted: 0, dailyVocabTotalAfter: 0,
      providersImported: 0, apiKeyProvidersImported: 0, promptsImported: 0, appRulesImported: 0,
      sharedAssets: { modelsCount: 0, modelsTotalBytes: 0, recordingsCount: 0, skillsCount: 0 },
    }),
  pickAudioFile: () => invokeOr<string | null>("pick_audio_file_dialog", null),
  importAndTranscribeAudioFile: (filePath: string) =>
    callBackend<ImportTranscribeOutcome>("import_and_transcribe_audio_file", { filePath }),
  readHistoryAudioDataUrl: (id: number) => invokeOr<string | null>("read_history_audio_data_url", null, { id }),
  updateHistoryText: (id: number, newText: string) =>
    invokeOr<HistoryEntry | null>("update_history_text", null, { id, newText }),
  repolishHistoryEntry: (id: number, modelId?: string) =>
    callBackend<HistoryEntry | null>("repolish_history_entry", { id, modelId: modelId ?? null }),
  retranscribeHistoryEntry: (id: number) => callBackend<HistoryEntry | null>("retranscribe_history_entry", { id }),
  retryLastRecording: () => callBackend<string>("retry_last_recording"),
  fetchMacosContactNames: () =>
    invokeOr<ContactsFetchOutcome>("fetch_macos_contact_names", { ok: false, names: [], error: "仅支持桌面运行态读取系统通讯录" }),
  batchUpsertHotwords: (items: HotwordImportItem[]) =>
    invokeOr<HotwordBatchImportResult>("batch_upsert_hotwords", { imported: items.length, skipped: 0 }, { items }),
  toggleHistorySaved: (id: number) => invokeOr<boolean>("toggle_history_saved", true, { id }),
  deleteHistoryEntry: (id: number) => invokeNoop("delete_history_entry", { id }),
  checkAppUpdate: () =>
    invokeOr<UpdateCheckOutcome>("check_app_update", {
      currentVersion: "2.0.0", latestVersion: "2.0.0", hasUpdate: false, releaseUrl: null, message: "当前已是最新版本 v2.0.0",
    }),
  getRemoteRecordStatus: () =>
    invokeOr<RemoteRecordStatus>("get_remote_record_status", { running: false, lanUrl: null, port: 33179, error: null }),
  getHardwareRecommendation: () =>
    invokeOr<HardwareRecommendation>("get_hardware_recommendation", {
      totalRamGb: 24, recommendedLlmId: "sayit-polish-4b-q4", recommendedAsrId: "qwen3-asr-0.6b-q8", summary: "推荐均衡本地模型。",
    }),
  upsertCustomModel: (input: CustomModelInput) => callBackend<AppSettings>("upsert_custom_model", { input }),
  deleteCustomModel: (modelId: string) => callBackend<AppSettings>("delete_custom_model", { modelId }),
  getSummarySnapshot: (periodKind: string, periodKey?: string) =>
    invokeOr<SummarySnapshot>(
      "get_summary_snapshot",
      () => ({
        periodKind,
        periodKey: periodKey ?? new Date().toISOString().slice(0, 10),
        report: null,
        clusters: [],
        totalEntries: 1,
        totalChars: 42,
        appDistribution: [["Cursor", 1]],
      }),
      { periodKind, periodKey: periodKey ?? null }
    ),
  generateSummary: (periodKind: string, periodKey?: string) =>
    invokeOr<SummarySnapshot>(
      "generate_summary",
      () => ({
        periodKind,
        periodKey: periodKey ?? new Date().toISOString().slice(0, 10),
        report: null,
        clusters: [],
        totalEntries: 1,
        totalChars: 42,
        appDistribution: [["Cursor", 1]],
      }),
      { periodKind, periodKey: periodKey ?? null }
    ),
  mergeTaskClusters: (sourceId: number, targetId: number, newTitle?: string) =>
    invokeNoop("merge_task_clusters", { sourceId, targetId, newTitle: newTitle ?? null }),
  deleteTaskCluster: (id: number) => invokeNoop("delete_task_cluster", { id }),
  listInstalledMacosApps: () => invokeOr<string[]>("list_installed_macos_apps", ["Cursor", "Xcode", "WeChat"]),
  getAppIcons: (appNames: string[]) =>
    invokeOr<Record<string, string>>("get_app_icons", {}, { appNames }),
  getKeyboardLayoutInfo: () =>
    invokeOr<KeyboardLayoutInfo>("get_keyboard_layout_info", {
      platform: "macos",
      formFactor: "ansi",
      layoutFamily: "qwerty",
      inputSourceName: "ABC",
      inputSourceId: "com.apple.keylayout.ABC",
      supportsNativeFn: true,
      keyLabels: {},
    }),
  getPendingRecovery: () =>
    invokeOr<PendingRecovery | null>("get_pending_recovery", null),
  retryRecoveryInsert: () =>
    invokeOr<boolean>("retry_recovery_insert", false),
  dismissPendingRecovery: () => invokeNoop("dismiss_pending_recovery"),
  getForceLocalOnce: () => invokeOr<boolean>("get_force_local_once", false),
  setForceLocalOnce: (enabled: boolean) =>
    invokeOr<boolean>("set_force_local_once", enabled, { enabled }),
  listenForceLocalOnce: (cb: (enabled: boolean) => void) =>
    listenEvent<boolean>("force-local-once-changed", cb),
  listenRecoveryEvents: async (
    onNeeded: (rec: PendingRecovery) => void,
    onCleared: () => void
  ): Promise<() => void> => {
    const [u1, u2] = await Promise.all([
      listenEvent<PendingRecovery>("dictation-recovery-needed", onNeeded),
      listenEvent<unknown>("dictation-recovery-cleared", () => onCleared()),
    ]);
    return () => {
      u1();
      u2();
    };
  },
  upsertPerAppRule: (rule: PerAppRule) => callBackend<AppSettings>("upsert_per_app_rule", { rule }),
  deletePerAppRule: (ruleId: string) => callBackend<AppSettings>("delete_per_app_rule", { ruleId }),
  getUsageAnalytics: (days = 30) =>
    invokeOr<UsageAnalytics>(
      "get_usage_analytics",
      () => ({
        days,
        totalEntries: 1,
        totalChars: 42,
        totalDurationMs: 3800,
        activeDays: 1,
        estimatedTypingSavedMs: 60_000,
        daily: [{ date: new Date().toISOString().slice(0, 10), entries: 1, chars: 42, durationMs: 3800 }],
        hourly: Array.from({ length: 24 }, () => 0),
        topApps: [{ appName: "Cursor", entries: 1, chars: 42 }],
      }),
      { days }
    ),
};
