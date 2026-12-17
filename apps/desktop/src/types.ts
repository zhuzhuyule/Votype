export type WorkbenchMode = "simple" | "pro";
export type ModelRole = "asr" | "llm";

export interface ModelCapabilities {
  supportsStreaming: boolean;
  supportsIntentTags: boolean;
  adaptiveThink: boolean;
  multiTask: boolean;
  localOnly: boolean;
  handlesRoutingNatively: boolean;
  languages: string[];
}

export interface ModelArtifact {
  fileName: string;
  sizeBytes: number;
  sha256: string | null;
  urls: string[];
  isDirectory: boolean;
}

export interface ModelDescriptor {
  id: string;
  displayName: string;
  providerId: string;
  role: ModelRole;
  runtime: string;
  tier: string;
  description: string;
  artifact: ModelArtifact | null;
  capabilities: ModelCapabilities;
}

export interface ResolvedModelEntry {
  descriptor: ModelDescriptor;
  installed: boolean;
  resolvedPath: string | null;
  sharedFromLegacy: boolean;
  skipCloudPreRouter: boolean;
}

export interface ProviderConfig {
  id: string;
  label: string;
  baseUrl: string;
  apiFormat: string;
  modelsEndpoint: string | null;
  supportsStructuredOutput: boolean;
  customHeaders: Record<string, string>;
}

export interface PromptSkill {
  id: string;
  name: string;
  description: string;
  prompt: string;
  outputMode: string;
  enabled: boolean;
  modelId: string | null;
}

export interface TitleRule {
  id: string;
  pattern: string;
  matchType: string;
  reviewPolicy: string;
  promptId: string | null;
}

export interface PerAppRule {
  id: string;
  name: string;
  apps: string[];
  reviewPolicy: string;
  promptId: string | null;
  translateToEnglish: boolean;
  disableSelectionClipboardFallback: boolean;
  titleRules?: TitleRule[];
}

export interface OpenAiApiSettings {
  enabled: boolean;
  host: string;
  port: number;
  basePath: string;
  allowLan: boolean;
  accessKey: string;
}

export type CapsuleEffectId =
  | "aurora_ribbon"
  | "stardust"
  | "bead_chain"
  | "acoustic_grid"
  | "column_refresh"
  | "fluid_dual";

export type CapsuleThemeId = "light" | "outline" | "dark";
export type AccentSkinId = "cobalt" | "teal";

export interface PendingRecovery {
  id: number;
  originPid: number;
  originApp: string;
  currentFrontApp: string | null;
  reason: string;
  text: string;
  rawText: string;
  historyId: number | null;
  createdAt: number;
}
export type CapsuleAnchorId = "cursor" | "bottom_center" | "notch";
export type MediaAudioPolicyId = "off" | "duck" | "mute";
export type QuickTranslateLangId = "off" | "en" | "ja" | "ko" | "zh";
export type KeyboardLayoutOverride =
  | "auto"
  | "mac_ansi"
  | "mac_iso"
  | "mac_jis"
  | "win_ansi"
  | "win_iso";

export interface KeyboardLayoutInfo {
  platform: "macos" | "windows" | "linux";
  formFactor: "ansi" | "iso" | "jis";
  layoutFamily: "qwerty" | "qwertz" | "azerty" | "jis";
  inputSourceName: string;
  inputSourceId: string;
  supportsNativeFn: boolean;
  keyLabels: Record<string, string>;
}

export interface AppSettings {
  workbenchMode: WorkbenchMode;
  theme: string;
  accentSkin?: AccentSkinId;
  capsuleEffect: CapsuleEffectId;
  capsuleTheme: CapsuleThemeId;
  capsuleAnchor: CapsuleAnchorId;
  closeDestroysWebview: boolean;
  mainWindowWidth?: number | null;
  mainWindowHeight?: number | null;
  activeAsrModelId: string;
  activeLlmModelId: string;
  polishEnabled: boolean;
  multiModelCompareIds: string[];
  activationMode: "smart" | "toggle" | "hold";
  dictateShortcut: string;
  rewriteShortcut: string;
  assistantShortcut: string;
  popupEditShortcut: string;
  pasteLastShortcut: string;
  openWorkbenchShortcut: string;
  mouseShakeOrbEnabled: boolean;
  mouseShakeSensitivity: number;
  ibeamRapidClickEnabled: boolean;
  ibeamRapidClickCount: number;
  preferredMicDevice: string | null;
  clamshellMicDevice: string | null;
  airpodsModeEnabled: boolean;
  muteMediaWhileRecording: boolean;
  mediaAudioPolicy: MediaAudioPolicyId;
  longFormChunkingEnabled: boolean;
  audioAutoEnhanceEnabled: boolean;
  prerollEnabled: boolean;
  soundFeedbackEnabled: boolean;
  soundTheme: string;
  soundVolume: number;
  recordingRetentionDays: number;
  historyLimit: number;
  autoStopSilenceMs: number;
  pasteMethod: string;
  insertBlacklistApps: string[];
  clipboardRestorePolicy: string;
  holdThresholdMs: number;
  autostartEnabled: boolean;
  startHidden: boolean;
  sidecarIdleTimeoutSecs: number;
  remoteRecordEnabled: boolean;
  remoteRecordPort: number;
  lengthRoutingEnabled: boolean;
  lengthRoutingThresholdChars: number;
  longTextLlmModelId: string | null;
  asrLanguage: string;
  preferredLanguages: string[];
  autoDetectLanguage: boolean;
  singleHotkeyMultiIntentEnabled: boolean;
  quickTranslateTargetLang: QuickTranslateLangId;
  uiLanguage: string;
  keyboardLayoutOverride?: KeyboardLayoutOverride;
  customModels: ModelDescriptor[];
  privacyRedactionEnabled: boolean;
  screenVocabEnabled: boolean;
  visionOcrFallbackEnabled: boolean;
  learningProfilesEnabled: boolean;
  globalSelectionRewriteEnabled: boolean;
  autoRewriteOnSelection: boolean;
  providers: ProviderConfig[];
  apiKeys: Record<string, { key: string; enabled: boolean; label: string | null }[]>;
  prompts: PromptSkill[];
  activePromptId: string | null;
  perAppRules: PerAppRule[];
  openaiApi: OpenAiApiSettings;
}

export interface ShortcutStatus {
  dictateShortcut: string;
  dictateRegistered: boolean;
  dictateError: string | null;
  rewriteShortcut: string;
  rewriteRegistered: boolean;
  popupEditShortcut: string;
  popupEditRegistered: boolean;
  assistantShortcut: string;
  assistantRegistered: boolean;
  pasteLastShortcut: string;
  pasteLastRegistered: boolean;
  openWorkbenchShortcut: string;
  openWorkbenchRegistered: boolean;
  activationMode: string;
}

export interface GatewayStatus {
  running: boolean;
  bindUrl: string | null;
  error: string | null;
}

export interface ModelDownloadEvent {
  modelId: string;
  downloadedBytes: number;
  totalBytes: number | null;
  percent: number;
  resumed: boolean;
  status: "downloading" | "completed" | "error";
  message: string | null;
}

export interface ProviderTestOutcome {
  ok: boolean;
  statusCode: number;
  latencyMs: number;
  message: string;
  discoveredModels: string[];
}

export interface PopupEditPayload {
  sessionId: number;
  historyId: number | null;
  originPid: number;
  originApp: string;
  originAppIconDataUrl?: string | null;
  sourceText: string;
  polishedText: string;
  activeText: string;
  diffChunks: DiffChunk[];
  rewriteTurns: [string, string][];
  voiceRecording: boolean;
}

export interface DictationEventPayload {
  phase: "idle" | "recording" | "transcribing" | "polishing" | "done" | "error";
  rawText: string | null;
  finalText: string | null;
  asrMs: number | null;
  polishMs: number | null;
  durationMs: number | null;
  appName: string | null;
  pasted: boolean;
  message: string | null;
}

export interface PermissionStatus {
  microphone: "granted" | "denied" | "not_determined" | "restricted" | string;
  microphoneGranted: boolean;
  accessibilityGranted: boolean;
  isDevMode: boolean;
  executablePath: string;
  signingHint: string | null;
}

export interface BootstrapState {
  version: string;
  settings: AppSettings;
  models: ResolvedModelEntry[];
  historyCount: number;
  hotwordsCount: number;
  dailyVocabCount: number;
  legacyAvailable: boolean;
  dataDir: string;
  rssMib: number;
  shortcutStatus: ShortcutStatus;
  dictationPhase: string;
  permissions: PermissionStatus;
  gatewayStatus: GatewayStatus;
}

export interface HistoryEntry {
  id: number;
  legacyId: number | null;
  fileName: string;
  timestamp: number;
  saved: boolean;
  title: string;
  transcriptionText: string;
  postProcessedText: string | null;
  postProcessModel: string | null;
  asrModel: string | null;
  language: string | null;
  durationMs: number | null;
  transcriptionMs: number | null;
  appName: string | null;
  windowTitle: string | null;
  status: string;
}

export interface HotwordRecord {
  id: number;
  target: string;
  originals: string[];
  category: string;
  confidence: number;
  useCount: number;
  status: string;
  source: string;
  forceReplace: boolean;
}

export interface ContactsFetchOutcome {
  ok: boolean;
  names: string[];
  error: string | null;
}

export interface HotwordImportItem {
  target: string;
  originals?: string[];
  category?: string;
  forceReplace?: boolean;
}

export interface HotwordBatchImportResult {
  imported: number;
  skipped: number;
}

export interface LearningRule {
  id: number;
  appScope: string;
  wrongForm: string;
  rightForm: string;
  category: string;
  confidence: number;
  positiveCount: number;
  negativeCount: number;
  status: string;
}

export interface PreferenceProfile {
  id: number;
  appScope: string;
  summaryText: string;
  status: string;
  sampleCount: number;
  positiveCount: number;
  negativeCount: number;
}

export interface LearningOverview {
  rules: LearningRule[];
  profiles: PreferenceProfile[];
  sampleCount: number;
}

export interface LegacyImportReport {
  sourceDir: string;
  targetDir: string;
  historyInserted: number;
  historyTotalAfter: number;
  hotwordsInserted: number;
  hotwordsTotalAfter: number;
  correctionsInserted: number;
  correctionsTotalAfter: number;
  dailyVocabInserted: number;
  dailyVocabTotalAfter: number;
  providersImported: number;
  apiKeyProvidersImported: number;
  promptsImported: number;
  appRulesImported: number;
  sharedAssets: {
    modelsCount: number;
    modelsTotalBytes: number;
    recordingsCount: number;
    skillsCount: number;
  };
}

export interface DiffChunk {
  kind: "equal" | "delete" | "insert";
  text: string;
}

export interface ReviewCandidate {
  modelId: string;
  modelLabel: string;
  outputText: string;
  latencyMs: number;
  diffChunks: DiffChunk[];
}

export interface ReviewSession {
  historyId: number | null;
  sourceText: string;
  activeText: string;
  candidates: ReviewCandidate[];
  rewriteTurns: [string, string][];
}

export interface RedactVocabPreview {
  redactedText: string;
  screenVocab: {
    englishTerms: string[];
    chineseTerms: string[];
    allTerms: string[];
  };
  preferenceContext: string;
}

export interface ImportTranscribeOutcome {
  rawText: string;
  finalText: string;
  fileName: string;
}

export interface UpdateCheckOutcome {
  currentVersion: string;
  latestVersion: string;
  hasUpdate: boolean;
  releaseUrl: string | null;
  message: string;
}

export interface RemoteRecordStatus {
  running: boolean;
  lanUrl: string | null;
  port: number;
  error: string | null;
}

export interface HardwareRecommendation {
  totalRamGb: number;
  recommendedLlmId: string;
  recommendedAsrId: string;
  summary: string;
}

export interface TaskCluster {
  id: number;
  periodKind: string;
  periodKey: string;
  title: string;
  summary: string;
  apps: string[];
  entryIds: number[];
  entryCount: number;
  totalChars: number;
  status: string;
  createdAt: number;
}

export interface SummaryReport {
  id: number;
  periodKind: string;
  periodKey: string;
  headline: string;
  markdownBody: string;
  totalEntries: number;
  totalChars: number;
  modelUsed: string;
  updatedAt: number;
}

export interface SummarySnapshot {
  periodKind: string;
  periodKey: string;
  report: SummaryReport | null;
  clusters: TaskCluster[];
  totalEntries: number;
  totalChars: number;
  appDistribution: [string, number][];
}

export interface DailyUsagePoint {
  date: string;
  entries: number;
  chars: number;
  durationMs: number;
}

export interface AppUsageItem {
  appName: string;
  entries: number;
  chars: number;
}

export interface UsageAnalytics {
  days: number;
  totalEntries: number;
  totalChars: number;
  totalDurationMs: number;
  activeDays: number;
  estimatedTypingSavedMs: number;
  daily: DailyUsagePoint[];
  hourly: number[];
  topApps: AppUsageItem[];
}

export interface CustomModelInput {
  id: string;
  displayName: string;
  role: "asr" | "llm";
  runtime: "local_asr_gguf" | "local_llm_gguf" | "online_llm" | "online_asr";
  providerId: string;
  localPath?: string | null;
  description?: string | null;
}
