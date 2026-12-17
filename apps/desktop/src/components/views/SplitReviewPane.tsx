import { useEffect, useMemo, useState } from "react";
import {
  BookPlus,
  Check,
  Copy,
  GitCompare,
  Loader2,
  Pencil,
  PencilLine,
  Play,
  RotateCcw,
  Send,
  SlidersHorizontal,
  Sparkles,
  Star,
  Trash2,
} from "lucide-react";
import { desktopApi } from "../../api";
import type { HistoryEntry } from "../../types";
import { PencilGuardBar } from "../ui/PencilGuardBar";
import { WaveformPlayer } from "../ui/WaveformPlayer";

interface DiffToken {
  op: "eq" | "ins" | "del";
  text: string;
}

/** Lightweight LCS character diff for instant side-by-side / inline comparison. */
function computeCharDiff(raw: string, final: string): DiffToken[] {
  const a = Array.from(raw);
  const b = Array.from(final);
  // Guard huge transcripts against quadratic LCS work
  if (a.length * b.length > 160_000) {
    return raw === final
      ? [{ op: "eq", text: final }]
      : [
          { op: "del", text: raw },
          { op: "ins", text: final },
        ];
  }
  const m = a.length;
  const n = b.length;
  const dp: Uint16Array[] = Array.from({ length: m + 1 }, () => new Uint16Array(n + 1));
  for (let i = m - 1; i >= 0; i--) {
    for (let j = n - 1; j >= 0; j--) {
      dp[i][j] =
        a[i] === b[j]
          ? dp[i + 1][j + 1] + 1
          : Math.max(dp[i + 1][j], dp[i][j + 1]);
    }
  }
  const out: DiffToken[] = [];
  const push = (op: DiffToken["op"], ch: string) => {
    const last = out[out.length - 1];
    if (last && last.op === op) last.text += ch;
    else out.push({ op, text: ch });
  };
  let i = 0;
  let j = 0;
  while (i < m && j < n) {
    if (a[i] === b[j]) {
      push("eq", a[i]);
      i++;
      j++;
    } else if (dp[i + 1][j] >= dp[i][j + 1]) {
      push("del", a[i]);
      i++;
    } else {
      push("ins", b[j]);
      j++;
    }
  }
  while (i < m) push("del", a[i++]);
  while (j < n) push("ins", b[j++]);
  return out;
}

function formatTime(ts: number): string {
  const d = new Date(ts * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function SplitReviewPane({
  entries,
  selectedId,
  onSelectId,
  onOpenReview,
  onMutated,
  onDeleteEntry,
  onQuickInsert,
  onTuneAppRule,
  onAddToDictionary,
}: {
  entries: HistoryEntry[];
  selectedId: number | null;
  onSelectId: (id: number) => void;
  onOpenReview: (entry: HistoryEntry) => void;
  onMutated?: () => void;
  onDeleteEntry?: (entry: HistoryEntry) => void;
  onQuickInsert?: (text: string) => Promise<boolean>;
  onTuneAppRule?: (appName: string, entryId: number) => void;
  onAddToDictionary?: (seedText: string, entryId: number) => void;
}) {
  const active = useMemo(
    () => entries.find((e) => e.id === selectedId) ?? entries[0] ?? null,
    [entries, selectedId]
  );
  const [tab, setTab] = useState<"polished" | "raw" | "compare">("compare");
  const [audioUrl, setAudioUrl] = useState<string | null>(null);
  const [loadingAudio, setLoadingAudio] = useState(false);
  const [editing, setEditing] = useState(false);
  const [guardOpen, setGuardOpen] = useState(false);
  const [draft, setDraft] = useState("");
  const [copied, setCopied] = useState(false);
  const [inserting, setInserting] = useState(false);
  const [busyOp, setBusyOp] = useState<"repolish" | "retranscribe" | null>(null);
  const [errMsg, setErrMsg] = useState<string | null>(null);

  useEffect(() => {
    setAudioUrl(null);
    setEditing(false);
    setGuardOpen(false);
    setErrMsg(null);
    if (active) {
      setDraft(active.postProcessedText ?? active.transcriptionText);
    }
  }, [active?.id]);

  // ArrowUp / ArrowDown quick navigation across entries (Votype reference interaction)
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (
        e.target instanceof HTMLInputElement ||
        e.target instanceof HTMLTextAreaElement ||
        e.target instanceof HTMLSelectElement
      ) {
        return;
      }
      if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
      if (!active || entries.length <= 1) return;
      const idx = entries.findIndex((x) => x.id === active.id);
      const next = entries[idx + (e.key === "ArrowDown" ? 1 : -1)];
      if (next) {
        e.preventDefault();
        onSelectId(next.id);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active, entries, onSelectId]);

  const diffTokens = useMemo(() => {
    if (!active) return [];
    return computeCharDiff(
      active.transcriptionText,
      active.postProcessedText ?? active.transcriptionText
    );
  }, [active]);

  if (!active) return null;

  const finalText = active.postProcessedText?.trim()
    ? active.postProcessedText
    : active.transcriptionText;

  const handleLoadAudio = async () => {
    if (audioUrl) {
      setAudioUrl(null);
      return;
    }
    setLoadingAudio(true);
    try {
      const url = await desktopApi.readHistoryAudioDataUrl(active.id);
      setAudioUrl(url);
    } finally {
      setLoadingAudio(false);
    }
  };

  const requestCancelEdit = () => {
    if (draft.trim() !== finalText.trim()) {
      setGuardOpen(true);
      return;
    }
    setEditing(false);
    setGuardOpen(false);
  };

  const handleCopy = () => {
    const text = tab === "raw" ? active.transcriptionText : finalText;
    navigator.clipboard?.writeText(text).catch(() => {});
    setCopied(true);
    setTimeout(() => setCopied(false), 1200);
  };

  const handleSaveEdit = async () => {
    if (!draft.trim()) return;
    await desktopApi.updateHistoryText(active.id, draft.trim());
    setEditing(false);
    onMutated?.();
  };

  const handleRepolish = async () => {
    setBusyOp("repolish");
    setErrMsg(null);
    try {
      await desktopApi.repolishHistoryEntry(active.id);
      onMutated?.();
    } catch (e) {
      setErrMsg(`重新润色失败：${String(e)}`);
    } finally {
      setBusyOp(null);
    }
  };

  const handleRetranscribe = async () => {
    setBusyOp("retranscribe");
    setErrMsg(null);
    try {
      await desktopApi.retranscribeHistoryEntry(active.id);
      onMutated?.();
    } catch (e) {
      setErrMsg(`重新识别失败：${String(e)}`);
    } finally {
      setBusyOp(null);
    }
  };

  return (
    <div className="votype-card grid min-h-[420px] grid-cols-1 overflow-hidden md:grid-cols-[270px_1fr]">
      {/* Left compact list column */}
      <div className="max-h-[540px] overflow-y-auto border-b border-[var(--border-hairline)] bg-[var(--bg-sidebar)]/55 p-2 md:border-r md:border-b-0">
        <div className="mb-1.5 flex items-center justify-between px-2 py-1 text-[11px] text-slate-400">
          <span>共 {entries.length} 条</span>
          <span>↑ / ↓ 快速切换</span>
        </div>
        <div className="space-y-1">
          {entries.slice(0, 30).map((item) => {
            const picked = item.id === active.id;
            const preview = item.postProcessedText?.trim() || item.transcriptionText;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => onSelectId(item.id)}
                className={`w-full rounded-[11px] px-3 py-2.5 text-left transition-colors ${
                  picked
                    ? "bg-[#EEF4FF] text-slate-900 ring-1 ring-[#D4E1FF]"
                    : "hover:bg-black/[0.035] text-slate-700"
                }`}
              >
                <div className="flex items-center gap-1.5 text-[11.5px]">
                  <span className="truncate font-semibold text-slate-800">
                    {item.appName ?? "桌面听写"}
                  </span>
                  {item.saved && (
                    <Star className="h-3 w-3 shrink-0 fill-amber-400 text-amber-500" />
                  )}
                  <span className="ml-auto shrink-0 tabular-nums text-[10.5px] text-slate-400">
                    {formatTime(item.timestamp)}
                  </span>
                </div>
                <p className="mt-1 line-clamp-2 text-[12px] leading-relaxed text-slate-600">
                  {preview}
                </p>
              </button>
            );
          })}
        </div>
      </div>

      {/* Right inspector detail panel */}
      <div className="flex flex-col justify-between p-5">
        <div>
          <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[var(--border-hairline)] pb-3.5">
            <div className="flex items-center gap-2.5">
              <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-[#EEF4FF] text-[14px] font-bold text-[#235DE2]">
                {(active.appName ?? "V").slice(0, 1).toUpperCase()}
              </div>
              <div>
                <div className="flex items-center gap-2">
                  <strong className="text-[15px] font-semibold text-slate-900">
                    {active.appName ?? "通用桌面听写"}
                  </strong>
                  {active.postProcessModel && (
                    <span className="rounded-md bg-[#EEF4FF] px-1.5 py-0.5 text-[10.5px] font-medium text-[#235DE2]">
                      {active.postProcessModel}
                    </span>
                  )}
                </div>
                <div className="tabular-nums mt-0.5 text-[11.5px] text-slate-400">
                  {formatTime(active.timestamp)}
                  {active.transcriptionMs != null && ` · 识别 ${active.transcriptionMs} ms`}
                </div>
              </div>
            </div>

            <div className="inline-flex rounded-[9px] bg-[var(--bg-subtle)] p-0.5 text-[11.5px]">
              {(
                [
                  ["polished", "润色稿"],
                  ["raw", "原始听写"],
                  ["compare", "增删对照"],
                ] as const
              ).map(([k, label]) => (
                <button
                  key={k}
                  type="button"
                  onClick={() => setTab(k)}
                  className={`rounded-[7px] px-2.5 py-1 font-medium transition-colors ${
                    tab === k
                      ? "bg-white text-slate-900 shadow-xs"
                      : "text-slate-500 hover:text-slate-800"
                  }`}
                >
                  {label}
                </button>
              ))}
            </div>
          </div>

          {/* Dual-form interactive waveform audio player */}
          {active.fileName && (
            <div className="mt-3.5 space-y-2">
              {audioUrl ? (
                <div className="space-y-1.5">
                  <WaveformPlayer src={audioUrl} seedKey={`split-${active.id}`} />
                  <div className="flex items-center justify-between px-1 text-[11px] text-slate-400">
                    <span>悬停波形可预览时间点，方向键微调 ±0.5 秒</span>
                    <button
                      type="button"
                      onClick={() => setAudioUrl(null)}
                      className="text-slate-500 hover:text-slate-800"
                    >
                      收起波形
                    </button>
                  </div>
                </div>
              ) : (
                <div className="flex flex-wrap items-center gap-2.5 rounded-xl bg-[#F5F8FF] px-3.5 py-2 ring-1 ring-[#D4E1FF]/70">
                  <button
                    type="button"
                    onClick={() => void handleLoadAudio()}
                    disabled={loadingAudio}
                    className="votype-press inline-flex h-7 items-center gap-1.5 rounded-full bg-[#235DE2] px-3 text-[11.5px] font-medium text-white hover:bg-[#1B4BC0]"
                  >
                    {loadingAudio ? (
                      <Loader2 className="h-3 w-3 animate-spin" />
                    ) : (
                      <Play className="h-3 w-3 fill-current" />
                    )}
                    回听原声波形
                  </button>
                  <span className="text-[11.5px] text-slate-500">
                    支持点阵/实线双形态波形、悬停时间预览与倍速精调
                  </span>
                </div>
              )}
            </div>
          )}

          {/* Main prose or inline diff */}
          {editing ? (
            <div className="mt-4 space-y-2">
              <textarea
                value={draft}
                onChange={(e) => setDraft(e.target.value)}
                rows={5}
                className="w-full rounded-xl border border-slate-200 bg-white p-3 text-[14px] leading-[1.8] text-slate-900"
              />
              {guardOpen ? (
                <PencilGuardBar
                  message="这条记录的修改尚未保存，确定放弃吗？"
                  onDiscard={() => {
                    setEditing(false);
                    setGuardOpen(false);
                    setDraft(finalText);
                  }}
                  onKeepEditing={() => setGuardOpen(false)}
                />
              ) : (
                <div className="flex justify-end gap-2">
                  <button
                    type="button"
                    onClick={requestCancelEdit}
                    className="votype-press h-7 rounded-lg border border-slate-200 bg-white px-3 text-xs text-slate-600"
                  >
                    取消
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleSaveEdit()}
                    className="votype-press h-7 rounded-lg bg-[#235DE2] px-3 text-xs font-medium text-white"
                  >
                    保存修改
                  </button>
                </div>
              )}
            </div>
          ) : tab === "compare" ? (
            <div className="mt-4 space-y-3">
              <div className="rounded-xl bg-slate-50/80 p-3.5 text-[14.5px] leading-[1.85] text-slate-800">
                {diffTokens.map((t, i) => (
                  <span
                    key={i}
                    className={
                      t.op === "ins"
                        ? "rounded bg-[#D9F6E9] px-0.5 text-[#097655]"
                        : t.op === "del"
                          ? "rounded bg-[#FCE7E5] px-0.5 text-[#B3403A] line-through"
                          : ""
                    }
                  >
                    {t.text}
                  </span>
                ))}
              </div>
              <div className="text-[11px] text-slate-400">
                绿色为润色新增或修正，红色删除线为去除的口癖与误识。
              </div>
            </div>
          ) : (
            <p className="mt-4 whitespace-pre-wrap text-[15px] leading-[1.85] text-slate-800">
              {tab === "raw" ? active.transcriptionText : finalText}
            </p>
          )}

          {errMsg && (
            <p className="mt-3 rounded-lg bg-rose-50 px-3 py-1.5 text-xs text-rose-700">
              {errMsg}
            </p>
          )}
        </div>

        {/* Action footer */}
        <div className="mt-5 flex flex-wrap items-center justify-between gap-2 border-t border-[var(--border-hairline)] pt-3.5">
          <div className="flex flex-wrap items-center gap-1.5">
            <button
              type="button"
              onClick={() => setEditing((v) => !v)}
              className="votype-press inline-flex h-7 items-center gap-1 rounded-lg border border-slate-200 bg-white px-2.5 text-[11.5px] font-medium text-slate-600 hover:bg-slate-50"
            >
              <Pencil className="h-3 w-3" />
              编辑
            </button>
            <button
              type="button"
              disabled={busyOp !== null}
              onClick={() => void handleRepolish()}
              className="votype-press inline-flex h-7 items-center gap-1 rounded-lg border border-slate-200 bg-white px-2.5 text-[11.5px] font-medium text-slate-600 hover:bg-blue-50 hover:text-[#235DE2] disabled:opacity-50"
            >
              {busyOp === "repolish" ? (
                <Loader2 className="h-3 w-3 animate-spin" />
              ) : (
                <Sparkles className="h-3 w-3" />
              )}
              重新润色
            </button>
            {active.fileName && (
              <button
                type="button"
                disabled={busyOp !== null}
                onClick={() => void handleRetranscribe()}
                className="votype-press inline-flex h-7 items-center gap-1 rounded-lg border border-slate-200 bg-white px-2.5 text-[11.5px] font-medium text-slate-600 hover:bg-blue-50 hover:text-[#235DE2] disabled:opacity-50"
              >
                {busyOp === "retranscribe" ? (
                  <Loader2 className="h-3 w-3 animate-spin" />
                ) : (
                  <RotateCcw className="h-3 w-3" />
                )}
                重新识别
              </button>
            )}
            {onTuneAppRule && active.appName && (
              <button
                type="button"
                onClick={() => onTuneAppRule(active.appName!, active.id)}
                className="votype-press inline-flex h-7 items-center gap-1 rounded-lg border border-slate-200 bg-white px-2.5 text-[11.5px] font-medium text-slate-600 hover:border-[#D4E1FF] hover:bg-[#EEF4FF] hover:text-[#235DE2]"
                title={`为「${active.appName}」配置下次听写的表达规则`}
              >
                <SlidersHorizontal className="h-3 w-3" />
                下次在「{active.appName}」这样写
              </button>
            )}
            {onAddToDictionary && (
              <button
                type="button"
                onClick={() => onAddToDictionary(finalText, active.id)}
                className="votype-press inline-flex h-7 items-center gap-1 rounded-lg border border-slate-200 bg-white px-2.5 text-[11.5px] font-medium text-slate-600 hover:border-[#D4E1FF] hover:bg-[#EEF4FF] hover:text-[#235DE2]"
                title="把本条关键词加入个人词典"
              >
                <BookPlus className="h-3 w-3" />
                加词典
              </button>
            )}
            <button
              type="button"
              onClick={async () => {
                if (onDeleteEntry) {
                  onDeleteEntry(active);
                } else {
                  await desktopApi.deleteHistoryEntry(active.id);
                  onMutated?.();
                }
              }}
              className="votype-press inline-flex h-7 items-center gap-1 rounded-lg border border-slate-200 bg-white px-2 text-[11.5px] text-slate-400 hover:border-rose-200 hover:bg-rose-50 hover:text-rose-600"
              title="删除记录（支持 ⌘Z 撤销）"
            >
              <Trash2 className="h-3 w-3" />
            </button>
          </div>

          <div className="flex flex-wrap items-center gap-1.5">
            <button
              type="button"
              onClick={() =>
                void desktopApi.openPopupEditManual(
                  active.transcriptionText,
                  finalText,
                  active.appName ?? undefined
                )
              }
              className="votype-press inline-flex h-7 items-center gap-1 rounded-lg border border-slate-200 bg-white px-2.5 text-[11.5px] font-medium text-slate-700 hover:bg-slate-50"
            >
              <PencilLine className="h-3.5 w-3.5 text-slate-400" />
              弹窗改写
            </button>
            <button
              type="button"
              onClick={() => onOpenReview(active)}
              className="votype-press inline-flex h-7 items-center gap-1 rounded-lg border border-[#D4E1FF] bg-[#EEF4FF] px-2.5 text-[11.5px] font-medium text-[#235DE2] hover:bg-blue-100/70"
            >
              <GitCompare className="h-3.5 w-3.5" />
              多模型复核
            </button>
            <button
              type="button"
              onClick={handleCopy}
              className="votype-press inline-flex h-7 items-center gap-1 rounded-lg border border-slate-200 bg-white px-2.5 text-[11.5px] font-medium text-slate-700 hover:bg-slate-50"
            >
              {copied ? <Check className="h-3.5 w-3.5 text-emerald-600" /> : <Copy className="h-3.5 w-3.5 text-slate-400" />}
              {copied ? "已复制" : "复制"}
            </button>
            <button
              type="button"
              disabled={inserting}
              onClick={async () => {
                if (inserting || !finalText.trim()) return;
                setInserting(true);
                try {
                  if (onQuickInsert) {
                    await onQuickInsert(finalText);
                  } else {
                    await desktopApi.quickInsertText(finalText);
                  }
                } finally {
                  setInserting(false);
                }
              }}
              title="直接切回上一个应用并插入本条内容"
              className="votype-press inline-flex h-7 items-center gap-1 rounded-lg bg-[var(--accent)] px-3 text-[11.5px] font-medium text-white hover:bg-[var(--accent-hover)] disabled:opacity-55"
            >
              {inserting ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Send className="h-3.5 w-3.5" strokeWidth={1.9} />
              )}
              快速插入
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
