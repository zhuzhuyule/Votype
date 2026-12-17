import { useEffect, useMemo, useRef, useState } from "react";
import {
  BookOpen,
  BookPlus,
  Check,
  CheckCircle2,
  Columns2,
  Copy,
  Cpu,
  Database,
  FileAudio,
  GitCompare,
  History,
  Keyboard,
  Languages,
  List,
  Loader2,
  MemoryStick,
  Mic,
  MoreHorizontal,
  Pencil,
  PencilLine,
  Play,
  RefreshCw,
  RotateCcw,
  Search,
  Send,
  ShieldAlert,
  SlidersHorizontal,
  Sparkles,
  Square,
  Star,
  Trash2,
  X,
} from "lucide-react";
import { desktopApi } from "../../api";
import {
  DailyActivityChart,
  type AnalyticsRangeDays,
} from "../charts/AnalyticsCharts";
import {
  ActionButton,
  CalloutBanner,
  EmptyState,
  KeycapCombo,
  PageHeader,
  SegmentedControl,
  StatusBadge,
} from "../ui/Primitives";
import { WaveformPlayer } from "../ui/WaveformPlayer";
import { SplitReviewPane } from "./SplitReviewPane";
import type {
  AppSettings,
  BootstrapState,
  DictationEventPayload,
  HistoryEntry,
  LegacyImportReport,
  UsageAnalytics,
} from "../../types";

interface Props {
  bootstrap: BootstrapState;
  history: HistoryEntry[];
  importReport: LegacyImportReport | null;
  importing: boolean;
  liveEvent: DictationEventPayload | null;
  onSearchHistory: (
    q: string,
    opts?: { startTs?: number; endTs?: number; limit?: number }
  ) => void;
  onTriggerLegacyImport: () => void;
  onToggleDictation: () => void;
  onOpenReview: (entry: HistoryEntry) => void;
  onJumpShortcuts: () => void;
  onRequestPermission: (kind: "microphone" | "accessibility") => void;
  onRefreshPermissions: () => void;
  onRefreshAll?: () => void;
  onPatchSettings?: (patch: Partial<AppSettings>) => void;
  externalAppFilter?: string | null;
  externalDateFilter?: string | null;
  initialPickedId?: number | null;
  onClearExternalFilters?: () => void;
  onDeleteEntry?: (entry: HistoryEntry) => void;
  onQuickInsert?: (text: string) => Promise<boolean>;
  onTuneAppRule?: (appName: string, entryId: number) => void;
  onAddToDictionary?: (seedText: string, entryId: number) => void;
}

function formatClockTime(ts: number): string {
  const d = new Date(ts * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function getDayGroupInfo(ts: number): { key: string; label: string } {
  const d = new Date(ts * 1000);
  const y = d.getFullYear();
  const m = d.getMonth() + 1;
  const day = d.getDate();
  const key = `${y}-${String(m).padStart(2, "0")}-${String(day).padStart(2, "0")}`;

  const now = new Date();
  const todayStart = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const itemStart = new Date(y, d.getMonth(), day).getTime();
  const diffDays = Math.round((todayStart - itemStart) / 86_400_000);

  if (diffDays === 0) return { key, label: "今天" };
  if (diffDays === 1) return { key, label: "昨天" };
  if (y === now.getFullYear()) return { key, label: `${m} 月 ${day} 日` };
  return { key, label: `${y} 年 ${m} 月 ${day} 日` };
}

function EntryAppBadge({
  appName,
  iconUrl,
}: {
  appName?: string | null;
  iconUrl?: string;
}) {
  const label = appName?.trim() || "桌面输入";
  if (iconUrl) {
    return (
      <img
        src={iconUrl}
        alt=""
        className="h-4 w-4 shrink-0 rounded-[4px] object-contain"
      />
    );
  }
  const initial = Array.from(label)[0]?.toUpperCase() ?? "V";
  return (
    <span className="inline-flex h-4 w-4 shrink-0 items-center justify-center rounded-[4px] bg-slate-200/75 text-[9.5px] font-semibold text-slate-600">
      {initial}
    </span>
  );
}

function EntryCard({
  entry,
  picked,
  appIconUrl,
  searchQuery,
  showTopDivider,
  onPick,
  onOpenReview,
  onMutated,
  onDeleteEntry,
  onQuickInsert,
  onTuneAppRule,
  onAddToDictionary,
}: {
  entry: HistoryEntry;
  picked: boolean;
  appIconUrl?: string;
  searchQuery: string;
  showTopDivider: boolean;
  onPick: () => void;
  onOpenReview: (entry: HistoryEntry) => void;
  onMutated?: () => void;
  onDeleteEntry?: (entry: HistoryEntry) => void;
  onQuickInsert?: (text: string) => Promise<boolean>;
  onTuneAppRule?: (appName: string, entryId: number) => void;
  onAddToDictionary?: (seedText: string, entryId: number) => void;
}) {
  const hasPolished = Boolean(
    entry.postProcessedText &&
      entry.postProcessedText.trim() &&
      entry.postProcessedText.trim() !== entry.transcriptionText.trim()
  );
  const [tab, setTab] = useState<"polished" | "raw">(
    hasPolished ? "polished" : "raw"
  );
  const [copied, setCopied] = useState(false);
  const [inserting, setInserting] = useState(false);
  const [inserted, setInserted] = useState(false);
  const [saved, setSaved] = useState(entry.saved);
  const [editing, setEditing] = useState(false);
  const [menuOpen, setMenuOpen] = useState(false);
  const [draft, setDraft] = useState(
    entry.postProcessedText ?? entry.transcriptionText
  );
  const [audioUrl, setAudioUrl] = useState<string | null>(null);
  const [loadingAudio, setLoadingAudio] = useState(false);
  const [repolishing, setRepolishing] = useState(false);
  const [retranscribing, setRetranscribing] = useState(false);
  const [retryErr, setRetryErr] = useState<string | null>(null);
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setSaved(entry.saved);
  }, [entry.saved]);

  useEffect(() => {
    if (!menuOpen) return;
    const onPointerDown = (ev: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(ev.target as Node)) {
        setMenuOpen(false);
      }
    };
    const onKeyDown = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") setMenuOpen(false);
    };
    document.addEventListener("mousedown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [menuOpen]);

  const shownText =
    tab === "polished" && entry.postProcessedText
      ? entry.postProcessedText
      : entry.transcriptionText;

  const trimmedQuery = searchQuery.trim().toLowerCase();
  const matchedRawOnly = Boolean(
    trimmedQuery &&
      tab === "polished" &&
      entry.postProcessedText &&
      !entry.postProcessedText.toLowerCase().includes(trimmedQuery) &&
      entry.transcriptionText.toLowerCase().includes(trimmedQuery)
  );

  const handleCopy = () => {
    navigator.clipboard?.writeText(shownText).catch(() => {});
    setCopied(true);
    setTimeout(() => setCopied(false), 1200);
  };

  const handleQuickInsert = async () => {
    if (inserting || !shownText.trim()) return;
    setInserting(true);
    try {
      const ok = onQuickInsert
        ? await onQuickInsert(shownText)
        : (await desktopApi.quickInsertText(shownText)).pasted;
      if (ok) {
        setInserted(true);
        setTimeout(() => setInserted(false), 1400);
      }
    } finally {
      setInserting(false);
    }
  };

  const handleLoadAudio = async () => {
    if (audioUrl) {
      setAudioUrl(null);
      return;
    }
    setLoadingAudio(true);
    try {
      const url = await desktopApi.readHistoryAudioDataUrl(entry.id);
      setAudioUrl(url);
    } finally {
      setLoadingAudio(false);
    }
  };

  const handleSaveEdit = async () => {
    if (!draft.trim()) return;
    await desktopApi.updateHistoryText(entry.id, draft.trim());
    setEditing(false);
    onMutated?.();
  };

  const handleRepolish = async () => {
    setMenuOpen(false);
    setRepolishing(true);
    setRetryErr(null);
    try {
      await desktopApi.repolishHistoryEntry(entry.id);
      onMutated?.();
    } catch (e) {
      setRetryErr(`重新润色失败：${String(e)}`);
    } finally {
      setRepolishing(false);
    }
  };

  const handleRetranscribe = async () => {
    setMenuOpen(false);
    setRetranscribing(true);
    setRetryErr(null);
    try {
      await desktopApi.retranscribeHistoryEntry(entry.id);
      onMutated?.();
    } catch (e) {
      setRetryErr(`重新识别失败：${String(e)}`);
    } finally {
      setRetranscribing(false);
    }
  };

  const handleToggleStar = async () => {
    const next = await desktopApi.toggleHistorySaved(entry.id);
    setSaved(next);
  };

  const handleDelete = async () => {
    setMenuOpen(false);
    if (onDeleteEntry) {
      onDeleteEntry(entry);
      return;
    }
    await desktopApi.deleteHistoryEntry(entry.id);
    onMutated?.();
  };

  const isProcessing = repolishing || retranscribing;

  return (
    <article
      onClick={() => {
        if (!picked) onPick();
      }}
      className={`group relative cursor-pointer rounded-[14px] px-4 transition-all duration-150 ${
        picked
          ? "my-1.5 bg-[var(--bg-selected)] py-3.5 ring-1 ring-[var(--accent-border)]"
          : "py-3 hover:bg-[var(--bg-hover)]"
      }`}
    >
      {/* Inset hairline divider between unpicked rows (hidden seamlessly next to picked/hovered rows) */}
      {!picked && showTopDivider && (
        <span
          aria-hidden="true"
          className="pointer-events-none absolute top-0 right-4 left-4 h-px bg-[var(--border-hairline)]/80 transition-opacity group-hover:opacity-0"
        />
      )}

      {/* Calm Metadata Row: App Identity + Time on left; ONLY 3 quiet ghost icons on right */}
      <div className="flex items-center justify-between gap-3">
        <div className="flex min-w-0 items-center gap-2 text-[12px]">
          <EntryAppBadge appName={entry.appName} iconUrl={appIconUrl} />
          <span
            className={`truncate ${
              picked
                ? "font-semibold tracking-[-0.01em] text-slate-900"
                : "font-medium text-slate-700"
            }`}
          >
            {entry.appName?.trim() || "桌面输入"}
          </span>
          <time className="shrink-0 tabular-nums text-[11.5px] text-slate-400">
            {formatClockTime(entry.timestamp)}
          </time>
          {saved && !picked && (
            <Star
              className="h-3 w-3 shrink-0 fill-amber-400 text-amber-500"
              strokeWidth={1.8}
            />
          )}
          {picked && entry.postProcessModel && (
            <span className="hidden truncate text-[11px] text-slate-400 sm:inline">
              · {entry.postProcessModel}
            </span>
          )}
          {picked && entry.transcriptionMs != null && (
            <span className="hidden shrink-0 tabular-nums text-[11px] text-slate-400 sm:inline">
              · {entry.transcriptionMs} ms
            </span>
          )}
          {isProcessing && (
            <span className="inline-flex items-center gap-1 text-[11px] font-medium text-[var(--accent)]">
              <Loader2 className="h-3 w-3 animate-spin" />
              {repolishing ? "重新润色中…" : "重新识别中…"}
            </span>
          )}
        </div>

        {/* Minimal ghost toolbar (Quick Insert, Copy, Star, More ⋯) — keeps header clean on every row */}
        <div
          className={`flex shrink-0 items-center gap-0.5 transition-opacity ${
            picked || menuOpen || copied || inserted || inserting
              ? "opacity-100"
              : "opacity-0 group-hover:opacity-100 focus-within:opacity-100"
          }`}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            type="button"
            disabled={inserting}
            onClick={() => void handleQuickInsert()}
            title="快速插入到上一个应用"
            aria-label="快速插入到上一个应用"
            className={`votype-press inline-flex h-7 w-7 items-center justify-center rounded-lg transition-colors disabled:opacity-55 ${
              inserted
                ? "bg-emerald-50 text-emerald-600"
                : "text-[var(--accent)]/85 hover:bg-[var(--accent-soft)] hover:text-[var(--accent)]"
            }`}
          >
            {inserting ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : inserted ? (
              <Check className="h-3.5 w-3.5" strokeWidth={2.2} />
            ) : (
              <Send className="h-3.5 w-3.5" strokeWidth={1.9} />
            )}
          </button>

          <button
            type="button"
            onClick={handleCopy}
            title={copied ? "已复制" : "复制文本"}
            aria-label={copied ? "已复制" : "复制文本"}
            className={`votype-press inline-flex h-7 w-7 items-center justify-center rounded-lg transition-colors ${
              copied
                ? "bg-emerald-50 text-emerald-600"
                : "text-slate-400 hover:bg-white/90 hover:text-slate-700"
            }`}
          >
            {copied ? (
              <Check className="h-3.5 w-3.5" strokeWidth={2.2} />
            ) : (
              <Copy className="h-3.5 w-3.5" strokeWidth={1.85} />
            )}
          </button>

          <button
            type="button"
            onClick={() => void handleToggleStar()}
            title={saved ? "取消收藏" : "收藏记录（防自动清理）"}
            aria-label={saved ? "取消收藏" : "收藏记录"}
            className={`votype-press inline-flex h-7 w-7 items-center justify-center rounded-lg transition-colors ${
              saved
                ? "text-amber-500 hover:bg-amber-50/80"
                : "text-slate-400 hover:bg-white/90 hover:text-amber-500"
            }`}
          >
            <Star
              className={`h-3.5 w-3.5 ${saved ? "fill-amber-400" : ""}`}
              strokeWidth={1.85}
            />
          </button>

          <div ref={menuRef} className="relative">
            <button
              type="button"
              aria-label="更多操作"
              aria-expanded={menuOpen}
              onClick={() => setMenuOpen((v) => !v)}
              title="更多操作"
              className={`votype-press inline-flex h-7 w-7 items-center justify-center rounded-lg transition-colors ${
                menuOpen
                  ? "bg-white text-slate-800 shadow-[var(--shadow-xs)]"
                  : "text-slate-400 hover:bg-white/90 hover:text-slate-700"
              }`}
            >
              <MoreHorizontal className="h-4 w-4" strokeWidth={1.9} />
            </button>

            {menuOpen && (
              <div
                role="menu"
                className="absolute top-8 right-0 z-30 w-44 rounded-xl border border-slate-200/90 bg-white/98 p-1 text-[12px] text-slate-700 shadow-[0_12px_32px_-8px_rgba(15,23,42,0.18)] backdrop-blur-md"
              >
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => {
                    setMenuOpen(false);
                    if (!picked) onPick();
                    setDraft(entry.postProcessedText ?? entry.transcriptionText);
                    setEditing(true);
                  }}
                  className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left transition-colors hover:bg-slate-100/80 hover:text-slate-900"
                >
                  <Pencil className="h-3.5 w-3.5 text-slate-400" strokeWidth={1.85} />
                  直接编辑
                </button>
                <button
                  type="button"
                  role="menuitem"
                  disabled={repolishing}
                  onClick={() => void handleRepolish()}
                  className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left transition-colors hover:bg-slate-100/80 hover:text-slate-900 disabled:opacity-45"
                >
                  <Sparkles className="h-3.5 w-3.5 text-[var(--accent)]" strokeWidth={1.85} />
                  重新润色
                </button>
                {entry.fileName && (
                  <button
                    type="button"
                    role="menuitem"
                    disabled={retranscribing}
                    onClick={() => void handleRetranscribe()}
                    className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left transition-colors hover:bg-slate-100/80 hover:text-slate-900 disabled:opacity-45"
                  >
                    <RotateCcw className="h-3.5 w-3.5 text-slate-400" strokeWidth={1.85} />
                    重新识别原录音
                  </button>
                )}
                {onAddToDictionary && (
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => {
                      setMenuOpen(false);
                      onAddToDictionary(shownText, entry.id);
                    }}
                    className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left transition-colors hover:bg-slate-100/80 hover:text-slate-900"
                  >
                    <BookPlus className="h-3.5 w-3.5 text-slate-400" strokeWidth={1.85} />
                    选词加入词典
                  </button>
                )}
                <div className="my-1 h-px bg-slate-100" />
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => void handleDelete()}
                  className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-rose-600 transition-colors hover:bg-rose-50"
                >
                  <Trash2 className="h-3.5 w-3.5" strokeWidth={1.85} />
                  删除记录
                </button>
              </div>
            )}
          </div>
        </div>
      </div>

      {/* Editorial Body Copy */}
      {editing ? (
        <div className="mt-2.5 space-y-2" onClick={(e) => e.stopPropagation()}>
          <textarea
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            rows={3}
            className="w-full rounded-xl border border-slate-200/90 bg-white p-3 text-[14px] leading-[1.7] text-slate-900"
          />
          <div className="flex justify-end gap-1.5">
            <button
              type="button"
              onClick={() => setEditing(false)}
              className="votype-press h-7 rounded-lg border border-slate-200 bg-white px-2.5 text-xs text-slate-600"
            >
              取消
            </button>
            <button
              type="button"
              onClick={() => void handleSaveEdit()}
              className="votype-press h-7 rounded-lg bg-[var(--accent)] px-3 text-xs font-medium text-white hover:bg-[var(--accent-hover)]"
            >
              保存修改
            </button>
          </div>
        </div>
      ) : (
        <>
          <p
            className={`mt-1.5 max-w-[74ch] ${
              picked
                ? "whitespace-pre-wrap text-[15px] leading-[1.74] font-[450] text-slate-900"
                : "line-clamp-2 text-[13.5px] leading-[1.66] text-slate-700"
            }`}
          >
            {shownText}
          </p>
          {matchedRawOnly && (
            <p className="mt-1 truncate text-[11.5px] text-slate-400">
              原文匹配：{entry.transcriptionText}
            </p>
          )}
        </>
      )}

      {/* Expanded Audio Waveform Player (on demand) */}
      {picked && audioUrl && (
        <div className="mt-3 max-w-lg" onClick={(e) => e.stopPropagation()}>
          <WaveformPlayer
            src={audioUrl}
            seedKey={`entry-${entry.id}`}
            compact
          />
        </div>
      )}

      {/* Calm Bottom Action Foot (Votype reference style — only on selected entry) */}
      {picked && !editing && (
        <div
          className="mt-3 flex flex-wrap items-center justify-between gap-2 border-t border-[var(--accent-border)]/55 pt-2.5"
          onClick={(e) => e.stopPropagation()}
        >
          <div className="flex flex-wrap items-center gap-1.5">
            {entry.fileName && (
              <button
                type="button"
                onClick={() => void handleLoadAudio()}
                disabled={loadingAudio}
                className={`votype-press inline-flex h-7 items-center gap-1.5 rounded-lg px-2.5 text-[12px] font-medium transition-colors ${
                  audioUrl
                    ? "bg-[var(--accent)] text-white"
                    : "bg-white/85 text-slate-600 ring-1 ring-slate-200/75 hover:bg-white hover:text-slate-900"
                }`}
              >
                {loadingAudio ? (
                  <Loader2 className="h-3 w-3 animate-spin" />
                ) : (
                  <Play className="h-3 w-3 fill-current" />
                )}
                {audioUrl ? "收起录音" : "听录音"}
              </button>
            )}

            {hasPolished && (
              <button
                type="button"
                onClick={() =>
                  setTab((t) => (t === "polished" ? "raw" : "polished"))
                }
                className="votype-press inline-flex h-7 items-center rounded-lg px-2.5 text-[12px] font-medium text-slate-500 transition-colors hover:bg-white/80 hover:text-slate-800"
              >
                {tab === "polished" ? "查看原文" : "返回润色稿"}
              </button>
            )}
          </div>

          <div className="flex flex-wrap items-center gap-1">
            {onTuneAppRule && entry.appName && (
              <button
                type="button"
                onClick={() => onTuneAppRule(entry.appName!, entry.id)}
                title={`下次在「${entry.appName}」里按定制规则听写`}
                className="votype-press inline-flex h-7 items-center gap-1 rounded-lg px-2.5 text-[12px] font-medium text-slate-500 transition-colors hover:bg-white/85 hover:text-[var(--accent)]"
              >
                <SlidersHorizontal className="h-3 w-3" strokeWidth={1.85} />
                下次这样写
              </button>
            )}

            <button
              type="button"
              onClick={() => onOpenReview(entry)}
              className="votype-press inline-flex h-7 items-center gap-1 rounded-lg px-2.5 text-[12px] font-medium text-slate-600 transition-colors hover:bg-white/85 hover:text-slate-900"
            >
              <GitCompare className="h-3.5 w-3.5 text-slate-400" strokeWidth={1.85} />
              复核
            </button>

            <button
              type="button"
              onClick={() =>
                void desktopApi.openPopupEditManual(
                  entry.transcriptionText,
                  entry.postProcessedText ?? entry.transcriptionText,
                  entry.appName ?? undefined
                )
              }
              className="votype-press inline-flex h-7 items-center gap-1 rounded-lg bg-white px-2.5 text-[12px] font-medium text-[var(--accent)] shadow-[var(--shadow-xs)] ring-1 ring-slate-200/80 transition-colors hover:bg-[var(--accent-soft)]/60"
            >
              <PencilLine className="h-3.5 w-3.5" strokeWidth={1.9} />
              改写
            </button>
          </div>
        </div>
      )}

      {retryErr && (
        <p className="mt-2 rounded-lg bg-rose-50 px-2.5 py-1.5 text-[11.5px] text-rose-700">
          {retryErr}
        </p>
      )}
    </article>
  );
}

export function DashboardView({
  bootstrap,
  history,
  importReport,
  importing,
  liveEvent,
  onSearchHistory,
  onTriggerLegacyImport,
  onToggleDictation,
  onOpenReview,
  onJumpShortcuts,
  onRequestPermission,
  onRefreshPermissions,
  onRefreshAll,
  onPatchSettings,
  externalAppFilter = null,
  externalDateFilter = null,
  initialPickedId = null,
  onClearExternalFilters,
  onDeleteEntry,
  onQuickInsert,
  onTuneAppRule,
  onAddToDictionary,
}: Props) {
  const [search, setSearch] = useState("");
  const [importingFile, setImportingFile] = useState(false);
  const [retryingLast, setRetryingLast] = useState(false);
  const [fileNotice, setFileNotice] = useState<string | null>(null);
  const [learnedNotice, setLearnedNotice] = useState<string | null>(null);
  const [rangeDays, setRangeDays] = useState<AnalyticsRangeDays>(30);
  const [selectedDate, setSelectedDate] = useState<string | null>(null);
  const [analytics, setAnalytics] = useState<UsageAnalytics | null>(null);
  const [layoutMode, setLayoutMode] = useState<"timeline" | "split">("timeline");
  const [onlySaved, setOnlySaved] = useState(false);
  const [pickedEntryId, setPickedEntryId] = useState<number | null>(null);
  const [dismissedErrorMsg, setDismissedErrorMsg] = useState<string | null>(null);
  const [appIcons, setAppIcons] = useState<Record<string, string>>({});
  const isRecording = liveEvent?.phase === "recording";

  useEffect(() => {
    if (liveEvent?.phase !== "error") {
      setDismissedErrorMsg(null);
    }
  }, [liveEvent?.phase, liveEvent?.message]);

  useEffect(() => {
    if (externalDateFilter !== undefined) {
      setSelectedDate(externalDateFilter);
    }
  }, [externalDateFilter]);

  useEffect(() => {
    if (initialPickedId != null) {
      setPickedEntryId(initialPickedId);
    }
  }, [initialPickedId]);

  const computeRangeBounds = (
    days: AnalyticsRangeDays,
    pickedDate: string | null
  ): { startTs?: number; endTs?: number; limit: number } => {
    if (pickedDate) {
      const [startIso, endIso] = pickedDate.includes("~")
        ? pickedDate.split("~")
        : [pickedDate, pickedDate];
      const startDt = new Date(`${startIso}T00:00:00`);
      const endDt = new Date(`${endIso ?? startIso}T23:59:59`);
      return {
        startTs: Number.isNaN(startDt.getTime())
          ? undefined
          : Math.floor(startDt.getTime() / 1000),
        endTs: Number.isNaN(endDt.getTime())
          ? undefined
          : Math.floor(endDt.getTime() / 1000),
        limit: 200,
      };
    }
    if (days > 0) {
      const d = new Date();
      d.setHours(0, 0, 0, 0);
      d.setDate(d.getDate() - (days - 1));
      return {
        startTs: Math.floor(d.getTime() / 1000),
        limit: 100,
      };
    }
    return { limit: 100 };
  };

  useEffect(() => {
    let active = true;
    void desktopApi.getUsageAnalytics(rangeDays).then((data) => {
      if (active) setAnalytics(data);
    });
    return () => {
      active = false;
    };
  }, [rangeDays, bootstrap.historyCount]);

  useEffect(() => {
    const bounds = computeRangeBounds(rangeDays, selectedDate);
    onSearchHistory(search, bounds);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [rangeDays, selectedDate, search, bootstrap.historyCount]);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let timer: number | null = null;
    void desktopApi.onLearningFeedback((msg) => {
      setLearnedNotice(msg);
      if (timer) window.clearTimeout(timer);
      timer = window.setTimeout(() => setLearnedNotice(null), 3500);
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      if (timer) window.clearTimeout(timer);
      unlisten?.();
    };
  }, []);

  const handleRetryLast = async () => {
    setRetryingLast(true);
    setFileNotice(null);
    try {
      await desktopApi.retryLastRecording();
      onRefreshAll?.();
    } catch (e) {
      setFileNotice(`免重说重试失败：${String(e)}`);
    } finally {
      setRetryingLast(false);
    }
  };

  const handleChangeRange = (next: AnalyticsRangeDays) => {
    setSelectedDate(null);
    setRangeDays(next);
  };

  const filteredHistory = useMemo(
    () =>
      history.filter((h) => {
        if (onlySaved && !h.saved) return false;
        if (externalAppFilter && (h.appName?.trim() ?? "") !== externalAppFilter) {
          return false;
        }
        return true;
      }),
    [externalAppFilter, history, onlySaved]
  );

  const visibleTimelineEntries = useMemo(
    () => filteredHistory.slice(0, 30),
    [filteredHistory]
  );

  const uniqueVisibleAppsKey = useMemo(() => {
    const set = new Set<string>();
    for (const h of visibleTimelineEntries) {
      const name = h.appName?.trim();
      if (name) set.add(name);
    }
    return [...set].sort().join("\u0000");
  }, [visibleTimelineEntries]);

  useEffect(() => {
    if (!uniqueVisibleAppsKey) return;
    const names = uniqueVisibleAppsKey.split("\u0000").filter(Boolean);
    let cancelled = false;
    void desktopApi.getAppIcons(names).then((icons) => {
      if (!cancelled && icons && Object.keys(icons).length > 0) {
        setAppIcons((prev) => ({ ...prev, ...icons }));
      }
    });
    return () => {
      cancelled = true;
    };
  }, [uniqueVisibleAppsKey]);

  const groupedTimeline = useMemo(() => {
    const groups: Array<{ key: string; label: string; items: HistoryEntry[] }> = [];
    for (const entry of visibleTimelineEntries) {
      const info = getDayGroupInfo(entry.timestamp);
      const last = groups[groups.length - 1];
      if (last && last.key === info.key) {
        last.items.push(entry);
      } else {
        groups.push({ key: info.key, label: info.label, items: [entry] });
      }
    }
    return groups;
  }, [visibleTimelineEntries]);

  const effectivePickedId =
    pickedEntryId != null && filteredHistory.some((h) => h.id === pickedEntryId)
      ? pickedEntryId
      : filteredHistory[0]?.id ?? null;
  const activeRangeLabel = selectedDate
    ? selectedDate
    : rangeDays === 7
      ? "近 7 天"
      : rangeDays === 30
        ? "近 30 天"
        : "全部";

  const handleImportAudioFile = async () => {
    const picked = await desktopApi.pickAudioFile();
    if (!picked) return;
    setImportingFile(true);
    setFileNotice(null);
    try {
      const res = await desktopApi.importAndTranscribeAudioFile(picked);
      setFileNotice(`已完成音视频文件转写（${res.finalText.length} 字），已存入历史记录。`);
      onRefreshAll?.();
    } catch (e) {
      setFileNotice(`文件转写失败：${String(e)}`);
    } finally {
      setImportingFile(false);
    }
  };
  const isBusy =
    liveEvent?.phase === "transcribing" || liveEvent?.phase === "polishing";
  const installedCount = bootstrap.models.filter((m) => m.installed).length;
  const sharedCount = bootstrap.models.filter((m) => m.sharedFromLegacy).length;
  const missingMic = !bootstrap.permissions.microphoneGranted;
  const missingAx = !bootstrap.permissions.accessibilityGranted;

  return (
    <div className="space-y-5">
      <PageHeader
        title="仪表盘"
        description="在任意软件按下全局热键即可呼出原生毛玻璃胶囊听写，松手自动润色并安全上屏。"
        actions={
          <>
            <ActionButton
              onClick={onJumpShortcuts}
              title="前往快捷键设置"
              className="gap-2"
            >
              <Keyboard className="h-3.5 w-3.5 text-[#2563EB]" strokeWidth={1.85} />
              <KeycapCombo raw={bootstrap.settings.dictateShortcut} size="xs" />
            </ActionButton>

            <ActionButton
              onClick={() => void handleImportAudioFile()}
              disabled={importingFile}
            >
              {importingFile ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin text-[#2563EB]" />
              ) : (
                <FileAudio className="h-3.5 w-3.5 text-[#2563EB]" strokeWidth={1.85} />
              )}
              {importingFile ? "转写中…" : "导入音视频"}
            </ActionButton>

            {bootstrap.legacyAvailable && (
              <ActionButton
                onClick={onTriggerLegacyImport}
                disabled={importing}
              >
                <Database className="h-3.5 w-3.5 text-slate-500" strokeWidth={1.85} />
                {importing ? "导入中…" : "只读导入旧库"}
              </ActionButton>
            )}

            <ActionButton
              variant={isRecording ? "danger" : "primary"}
              onClick={onToggleDictation}
              disabled={isBusy}
              className="px-3.5"
            >
              {isRecording ? (
                <>
                  <Square className="h-3 w-3 fill-current" />
                  停止录音
                </>
              ) : isBusy ? (
                <>
                  <Mic className="h-3.5 w-3.5 animate-pulse" />
                  {liveEvent?.phase === "polishing" ? "润色中…" : "识别中…"}
                </>
              ) : (
                <>
                  <Mic className="h-3.5 w-3.5" strokeWidth={2} />
                  一键试录
                </>
              )}
            </ActionButton>
          </>
        }
      />

      {/* Quick-Translate Active Guard Banner (prevents forgetting active translation mode) */}
      {bootstrap.settings.quickTranslateTargetLang &&
        bootstrap.settings.quickTranslateTargetLang !== "off" && (
          <CalloutBanner
            tone="info"
            icon={Languages}
            title={`快捷语音翻译生效中：当前听写将自动译为${
              bootstrap.settings.quickTranslateTargetLang === "en"
                ? "英文"
                : bootstrap.settings.quickTranslateTargetLang === "ja"
                  ? "日文"
                  : bootstrap.settings.quickTranslateTargetLang === "ko"
                    ? "韩文"
                    : "中文"
            }`}
            description="点击右侧按钮或通过菜单栏托盘可随时一键切回正常润色模式。"
            actions={
              onPatchSettings ? (
                <ActionButton
                  onClick={() =>
                    onPatchSettings({ quickTranslateTargetLang: "off" })
                  }
                >
                  恢复正常润色
                </ActionButton>
              ) : undefined
            }
          />
        )}

      {/* Live macOS Permission Guard Banner */}
      {(missingMic || missingAx) && (
        <CalloutBanner
          tone="warning"
          icon={ShieldAlert}
          title={
            missingMic && missingAx
              ? "缺少麦克风与辅助功能权限"
              : missingMic
                ? "缺少麦克风权限，无法采集语音"
                : "缺少辅助功能权限（当前以剪贴板兜底）"
          }
          description={bootstrap.permissions.signingHint ?? undefined}
          actions={
            <>
              {missingMic && (
                <button
                  type="button"
                  onClick={() => onRequestPermission("microphone")}
                  className="votype-press h-7 rounded-[7px] bg-amber-600 px-2.5 text-[11.5px] font-medium text-white hover:bg-amber-700"
                >
                  授权麦克风
                </button>
              )}
              {missingAx && (
                <button
                  type="button"
                  onClick={() => onRequestPermission("accessibility")}
                  className="votype-press h-7 rounded-[7px] bg-slate-900 px-2.5 text-[11.5px] font-medium text-white hover:bg-slate-800"
                >
                  授权辅助功能
                </button>
              )}
              <ActionButton size="sm" onClick={onRefreshPermissions}>
                <RefreshCw className="h-3 w-3" strokeWidth={2} />
                刷新
              </ActionButton>
            </>
          }
        />
      )}

      {/* Recoverable Error Notice Only (live streaming/done output stays in native capsule & timeline below) */}
      {liveEvent?.phase === "error" &&
        liveEvent.message !== dismissedErrorMsg && (
          <div
            role="alert"
            className="votype-card flex flex-wrap items-center justify-between gap-2 bg-rose-50/75 px-4 py-2.5 text-xs text-rose-900 ring-1 ring-rose-200/80"
          >
            <span className="font-medium">
              {liveEvent.message ?? "听写处理异常，可免重说直接重试"}
            </span>
            <div className="flex items-center gap-2">
              <button
                type="button"
                disabled={retryingLast}
                onClick={() => void handleRetryLast()}
                className="votype-press inline-flex h-6 items-center gap-1 rounded-md bg-rose-600 px-2.5 text-[11px] font-medium text-white hover:bg-rose-700 disabled:opacity-50"
              >
                {retryingLast ? (
                  <Loader2 className="h-3 w-3 animate-spin" />
                ) : (
                  <RotateCcw className="h-3 w-3" strokeWidth={2} />
                )}
                {retryingLast ? "重试中…" : "免重说一键重试"}
              </button>
              <button
                type="button"
                aria-label="关闭错误提示"
                onClick={() =>
                  setDismissedErrorMsg(liveEvent.message ?? "__error__")
                }
                className="rounded p-0.5 text-rose-500 hover:bg-rose-100 hover:text-rose-800"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            </div>
          </div>
        )}

      {learnedNotice && (
        <div className="votype-card flex items-center justify-between gap-2 bg-emerald-50/75 px-4 py-2.5 text-xs text-emerald-900 ring-1 ring-emerald-200/80">
          <div className="flex items-center gap-2 font-medium">
            <Sparkles className="h-3.5 w-3.5 text-emerald-600" strokeWidth={2} />
            <span>{learnedNotice}</span>
          </div>
          <button
            type="button"
            onClick={() => setLearnedNotice(null)}
            className="text-emerald-600 hover:text-emerald-900"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      )}

      {fileNotice && (
        <div className="votype-card flex items-center justify-between gap-2 bg-blue-50/70 px-4 py-2.5 text-xs text-blue-950 ring-1 ring-blue-200/80">
          <span>{fileNotice}</span>
          <button
            type="button"
            onClick={() => setFileNotice(null)}
            className="text-blue-600 hover:text-blue-900"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      )}

      {importReport && (
        <div className="votype-card flex flex-wrap items-center justify-between gap-2 bg-emerald-50/60 px-4 py-2.5 text-xs text-emerald-950 ring-1 ring-emerald-200/80">
          <div className="flex items-center gap-2">
            <CheckCircle2 className="h-4 w-4 text-emerald-600" strokeWidth={2} />
            <span>
              已完成只读无损迁移：历史{" "}
              <strong className="tabular-nums">
                {importReport.historyTotalAfter.toLocaleString()}
              </strong>{" "}
              条、热词{" "}
              <strong className="tabular-nums">
                {importReport.hotwordsTotalAfter}
              </strong>{" "}
              条、零拷贝共享旧库模型{" "}
              <strong className="tabular-nums">
                {importReport.sharedAssets.modelsCount}
              </strong>{" "}
              个。
            </span>
          </div>
        </div>
      )}

      {/* Compact Unified Metric Ribbon */}
      <div className="votype-card grid grid-cols-2 divide-y divide-slate-100 overflow-hidden sm:grid-cols-4 sm:divide-x sm:divide-y-0">
        {[
          {
            icon: History,
            label: "累计听写",
            value: bootstrap.historyCount.toLocaleString(),
            sub: "WAL 单连接库",
          },
          {
            icon: BookOpen,
            label: "热词与词库",
            value: (
              bootstrap.hotwordsCount + bootstrap.dailyVocabCount
            ).toLocaleString(),
            sub: `热词 ${bootstrap.hotwordsCount} · 每日词 ${bootstrap.dailyVocabCount}`,
          },
          {
            icon: Cpu,
            label: "模型池就绪",
            value: `${installedCount} 个`,
            sub: `共享旧库 ${sharedCount} 个`,
          },
          {
            icon: MemoryStick,
            label: "后台内存",
            value: `${bootstrap.rssMib.toFixed(0)} MiB`,
            sub: "关窗即毁 WebView",
          },
        ].map((kpi) => {
          const KpiIcon = kpi.icon;
          return (
            <div key={kpi.label} className="px-4 py-3.5">
              <div className="flex items-center gap-1.5 text-[11.5px] font-medium text-slate-500">
                <KpiIcon className="h-3.5 w-3.5 text-slate-400" strokeWidth={1.85} />
                <span>{kpi.label}</span>
              </div>
              <div className="tabular-nums mt-1 text-[22px] font-semibold tracking-[-0.025em] text-slate-900">
                {kpi.value}
              </div>
              <div className="mt-0.5 text-[11px] text-slate-400">{kpi.sub}</div>
            </div>
          );
        })}
      </div>

      {/* Daily Activity Bar Chart (Votype-inspired, click bar to filter day/week) */}
      <DailyActivityChart
        analytics={analytics}
        rangeDays={rangeDays}
        selectedDate={selectedDate}
        onChangeRange={handleChangeRange}
        onSelectDate={setSelectedDate}
      />

      {/* History Timeline & Split-Pane Review */}
      <div className="space-y-3 pt-1">
        <div className="flex flex-wrap items-center justify-between gap-2.5">
          <div className="flex flex-wrap items-center gap-2">
            <h2 className="text-[14px] font-semibold tracking-[-0.01em] text-slate-900">
              最近听写记录
            </h2>
            <StatusBadge
              tone={
                selectedDate || search.trim() || externalAppFilter || onlySaved
                  ? "info"
                  : "neutral"
              }
            >
              <span className="tabular-nums">
                {activeRangeLabel}
                {externalAppFilter ? ` · ${externalAppFilter}` : ""} · 显示{" "}
                {filteredHistory.length} 条
              </span>
            </StatusBadge>
            {(externalAppFilter || externalDateFilter) && onClearExternalFilters && (
              <button
                type="button"
                onClick={onClearExternalFilters}
                className="inline-flex items-center gap-1 rounded-md bg-[#EEF4FF] px-2 py-0.5 text-[11px] font-medium text-[#235DE2] hover:bg-blue-100/80"
              >
                清除侧栏筛选
                <X className="h-3 w-3" />
              </button>
            )}
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={() => setOnlySaved((v) => !v)}
              className={`votype-press inline-flex h-8 items-center gap-1 rounded-lg border px-2.5 text-[11.5px] font-medium transition-colors ${
                onlySaved
                  ? "border-amber-200 bg-amber-50 text-amber-700"
                  : "border-slate-200/90 bg-white text-slate-600 hover:bg-slate-50"
              }`}
            >
              <Star
                className={`h-3 w-3 ${onlySaved ? "fill-amber-400 text-amber-500" : ""}`}
              />
              收藏
            </button>
            <SegmentedControl
              size="sm"
              ariaLabel="记录浏览视图"
              value={layoutMode}
              onChange={(v) => setLayoutMode(v as "timeline" | "split")}
              options={[
                {
                  value: "timeline",
                  label: "时间线",
                  icon: <List className="h-3.5 w-3.5" />,
                },
                {
                  value: "split",
                  label: "双栏复核",
                  icon: <Columns2 className="h-3.5 w-3.5" />,
                },
              ]}
            />
            <div className="relative w-[220px]">
              <Search className="pointer-events-none absolute top-2 left-2.5 h-3.5 w-3.5 text-slate-400" />
              <input
                type="text"
                value={search}
                onChange={(e) => {
                  setSearch(e.target.value);
                }}
                placeholder="搜索原文、润色或应用…"
                className="votype-input w-full pr-7 pl-8"
              />
              {search && (
                <button
                  type="button"
                  aria-label="清空搜索"
                  onClick={() => {
                    setSearch("");
                  }}
                  className="absolute top-1.5 right-1.5 rounded p-0.5 text-slate-400 hover:bg-slate-100 hover:text-slate-700"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              )}
            </div>
          </div>
        </div>

        {filteredHistory.length === 0 ? (
          <div className="votype-card">
            <EmptyState
              icon={search.trim() || selectedDate ? Search : Mic}
              title={
                selectedDate
                  ? `${selectedDate} 暂无匹配的听写记录`
                  : search.trim()
                    ? `未找到包含「${search.trim()}」的听写记录`
                    : "暂无听写记录"
              }
              description={
                selectedDate
                  ? "点击图表上的日期筛选标签可清除日期筛选查看全部记录。"
                  : search.trim()
                    ? "尝试更换关键词，或清空搜索查看全部历史。"
                    : "按下全局快捷键或点击右上角「一键试录」即可体验实时流式听写。"
              }
            />
          </div>
        ) : layoutMode === "split" ? (
          <SplitReviewPane
            entries={filteredHistory}
            selectedId={effectivePickedId}
            onSelectId={setPickedEntryId}
            onOpenReview={onOpenReview}
            onMutated={onRefreshAll}
            onDeleteEntry={onDeleteEntry}
            onQuickInsert={onQuickInsert}
            onTuneAppRule={onTuneAppRule}
            onAddToDictionary={onAddToDictionary}
          />
        ) : (
          <div className="votype-card overflow-visible p-2">
            {groupedTimeline.map((group, groupIdx) => (
              <section
                key={group.key}
                className={groupIdx > 0 ? "mt-3 pt-1" : ""}
              >
                <div className="flex items-baseline gap-2 px-3 pt-1.5 pb-1 text-[12px]">
                  <h3 className="font-semibold tracking-[-0.01em] text-slate-700">
                    {group.label}
                  </h3>
                  <span className="tabular-nums text-[11px] text-slate-400">
                    {group.items.length} 条
                  </span>
                </div>
                {group.items.map((entry, idx) => {
                  const prevEntry = idx > 0 ? group.items[idx - 1] : null;
                  const isPicked = entry.id === effectivePickedId;
                  const prevPicked =
                    prevEntry != null && prevEntry.id === effectivePickedId;
                  return (
                    <EntryCard
                      key={entry.id}
                      entry={entry}
                      picked={isPicked}
                      appIconUrl={
                        entry.appName ? appIcons[entry.appName.trim()] : undefined
                      }
                      searchQuery={search}
                      showTopDivider={idx > 0 && !prevPicked}
                      onPick={() => setPickedEntryId(entry.id)}
                      onOpenReview={onOpenReview}
                      onMutated={onRefreshAll}
                      onDeleteEntry={onDeleteEntry}
                      onQuickInsert={onQuickInsert}
                      onTuneAppRule={onTuneAppRule}
                      onAddToDictionary={onAddToDictionary}
                    />
                  );
                })}
              </section>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
