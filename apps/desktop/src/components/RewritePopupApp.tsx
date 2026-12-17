import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  Check,
  ChevronLeft,
  ChevronRight,
  GitCompare,
  History,
  Loader2,
  Mic,
  RotateCcw,
  Send,
  Sparkles,
  Square,
} from "lucide-react";
import { desktopApi } from "../api";
import type { PopupEditPayload } from "../types";
import { PencilGuardBar } from "./ui/PencilGuardBar";

interface DraftVersion {
  label: string;
  text: string;
}

const MIN_POPUP_WIDTH = 540;
const MAX_POPUP_WIDTH = 680;
const MIN_POPUP_HEIGHT = 320;
const QUICK_INSTRUCTIONS = ["更简洁", "更正式书面", "整理成要点列表", "翻译成英文"];

function estimatePopupWidth(text: string): number {
  let units = 0;
  let breaks = 0;
  for (const ch of text) {
    if (ch === "\n") {
      breaks += 1;
    } else {
      units += ch.charCodeAt(0) <= 0x7f ? 0.56 : 1.0;
    }
  }
  if (units <= 96 && breaks <= 3) {
    return MIN_POPUP_WIDTH;
  }
  const extra = Math.min((units - 96) * 0.7, MAX_POPUP_WIDTH - MIN_POPUP_WIDTH);
  return Math.round(Math.min(MAX_POPUP_WIDTH, Math.max(MIN_POPUP_WIDTH, MIN_POPUP_WIDTH + extra)));
}

function estimateFallbackTextHeight(text: string, targetWidth: number): number {
  const usableW = Math.max(260, targetWidth - 64);
  const unitsPerLine = Math.max(18, usableW / 14.2);
  let lines = 0;
  for (const para of text.split("\n")) {
    let units = 0;
    for (const ch of para) {
      units += ch.charCodeAt(0) <= 0x7f ? 0.56 : 1.0;
    }
    lines += Math.max(1, Math.ceil(units / unitsPerLine));
  }
  return Math.ceil((Math.max(1, lines) + 1.5) * 24.5 + 26);
}

function computeSimpleDiff(
  a: string,
  b: string
): Array<{ kind: "equal" | "insert" | "delete"; text: string }> {
  const ca = Array.from(a);
  const cb = Array.from(b);
  const m = ca.length;
  const n = cb.length;
  if (m * n > 30_000) {
    return a === b
      ? [{ kind: "equal", text: a }]
      : [
          { kind: "delete", text: a },
          { kind: "insert", text: b },
        ];
  }
  const dp: number[][] = Array.from({ length: m + 1 }, () =>
    new Array<number>(n + 1).fill(0)
  );
  for (let i = m - 1; i >= 0; i--) {
    for (let j = n - 1; j >= 0; j--) {
      dp[i][j] =
        ca[i] === cb[j]
          ? dp[i + 1][j + 1] + 1
          : Math.max(dp[i + 1][j], dp[i][j + 1]);
    }
  }
  const out: Array<{ kind: "equal" | "insert" | "delete"; text: string }> = [];
  const push = (kind: "equal" | "insert" | "delete", ch: string) => {
    const last = out[out.length - 1];
    if (last && last.kind === kind) last.text += ch;
    else out.push({ kind, text: ch });
  };
  let i = 0;
  let j = 0;
  while (i < m && j < n) {
    if (ca[i] === cb[j]) {
      push("equal", ca[i]);
      i++;
      j++;
    } else if (dp[i + 1][j] >= dp[i][j + 1]) {
      push("delete", ca[i]);
      i++;
    } else {
      push("insert", cb[j]);
      j++;
    }
  }
  while (i < m) push("delete", ca[i++]);
  while (j < n) push("insert", cb[j++]);
  return out;
}

export function RewritePopupApp() {
  const [payload, setPayload] = useState<PopupEditPayload | null>(null);
  const [text, setText] = useState("");
  const [versions, setVersions] = useState<DraftVersion[]>([]);
  const [versionIdx, setVersionIdx] = useState(0);
  const [diffBaseline, setDiffBaseline] = useState<"original" | "previous">("original");
  const [instruction, setInstruction] = useState("");
  const [showDiff, setShowDiff] = useState(false);
  const [showQuickChips, setShowQuickChips] = useState(false);
  const [peekOriginal, setPeekOriginal] = useState(false);
  const [guardOpen, setGuardOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [voiceActive, setVoiceActive] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const headerRef = useRef<HTMLElement>(null);
  const statusBarRef = useRef<HTMLDivElement>(null);
  const commandDockRef = useRef<HTMLDivElement>(null);
  const footerRef = useRef<HTMLElement>(null);
  const mirrorRef = useRef<HTMLDivElement>(null);
  const lastResizeRef = useRef<{ w: number; h: number }>({ w: 0, h: 0 });

  const currentVersion = versions[versionIdx] ?? null;
  const isDirty =
    payload != null &&
    text !== (currentVersion?.text ?? payload.activeText);

  const requestCancel = () => {
    if (isDirty && !guardOpen) {
      setGuardOpen(true);
      return;
    }
    void desktopApi.popupCancelEdit();
  };

  useEffect(() => {
    void desktopApi.getPopupEditState().then((st) => {
      if (st) {
        setPayload(st);
        setText(st.activeText);
        setVersions([{ label: "初始润色稿", text: st.activeText }]);
        setVersionIdx(0);
        setVoiceActive(st.voiceRecording);
      }
    });
    let unlisten: (() => void) | null = null;
    void desktopApi
      .listenPopupEditUpdates((next) => {
        setPayload(next);
        setText(next.activeText);
        setVoiceActive(next.voiceRecording);
        const latestCmd =
          next.rewriteTurns.length > 0
            ? next.rewriteTurns[next.rewriteTurns.length - 1][0]
            : "语音改写";
        setVersions((prev) => {
          if (prev.length === 0) {
            setVersionIdx(0);
            return [{ label: "初始润色稿", text: next.activeText }];
          }
          if (prev[prev.length - 1].text === next.activeText) {
            return prev;
          }
          const updated = [...prev, { label: latestCmd, text: next.activeText }];
          setVersionIdx(updated.length - 1);
          return updated;
        });
      })
      .then((fn) => {
        unlisten = fn;
      });
    return () => {
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    const focusEditor = () => {
      const el = textareaRef.current;
      if (!el) return;
      el.focus();
      const len = el.value.length;
      el.setSelectionRange(len, len);
    };
    const raf = window.requestAnimationFrame(focusEditor);
    window.addEventListener("focus", focusEditor);
    return () => {
      window.cancelAnimationFrame(raf);
      window.removeEventListener("focus", focusEditor);
    };
  }, [payload?.sessionId]);

  const activeDiffChunks = useMemo(() => {
    if (!payload) return [];
    if (diffBaseline === "previous" && versionIdx > 0) {
      return computeSimpleDiff(versions[versionIdx - 1].text, text);
    }
    return computeSimpleDiff(payload.sourceText, text);
  }, [diffBaseline, payload, text, versionIdx, versions]);

  const diffStats = useMemo(() => {
    if (!payload) return { added: 0, removed: 0 };
    let added = 0;
    let removed = 0;
    for (const chunk of payload.diffChunks) {
      if (chunk.kind === "insert") added += chunk.text.length;
      else if (chunk.kind === "delete") removed += chunk.text.length;
    }
    return { added, removed };
  }, [payload]);

  const displayText = peekOriginal && payload ? payload.sourceText : text;
  const mirrorText = useMemo(() => {
    if (showDiff && payload) {
      return activeDiffChunks.map((c) => c.text).join("");
    }
    return displayText;
  }, [activeDiffChunks, displayText, payload, showDiff]);

  // Auto-adapt popup dimensions so long text expands cleanly without producing scrollbars,
  // while keeping MIN_POPUP_WIDTH x MIN_POPUP_HEIGHT as the compact baseline floor.
  useLayoutEffect(() => {
    if (!payload && !text) return;
    const timer = window.setTimeout(() => {
      const desiredWidth = estimatePopupWidth(mirrorText);
      const measuredMirrorH = mirrorRef.current?.scrollHeight ?? 0;
      const bodyH =
        measuredMirrorH > 24
          ? measuredMirrorH
          : estimateFallbackTextHeight(mirrorText, desiredWidth);
      const measuredChromeH =
        (headerRef.current?.offsetHeight ?? 0) +
        (statusBarRef.current?.offsetHeight ?? 0) +
        (commandDockRef.current?.offsetHeight ?? 0) +
        (footerRef.current?.offsetHeight ?? 0);
      const chromeH =
        measuredChromeH > 60
          ? measuredChromeH + 16
          : 186 + (showQuickChips ? 34 : 0) + (error ? 28 : 0);
      const desiredHeight = Math.max(MIN_POPUP_HEIGHT, Math.ceil(bodyH + chromeH));

      const prev = lastResizeRef.current;
      if (
        Math.abs(prev.w - desiredWidth) >= 4 ||
        Math.abs(prev.h - desiredHeight) >= 4
      ) {
        lastResizeRef.current = { w: desiredWidth, h: desiredHeight };
        void desktopApi.popupResizeWindow(desiredWidth, desiredHeight);
      }
    }, 32);
    return () => window.clearTimeout(timer);
  }, [error, mirrorText, payload, showDiff, showQuickChips, text]);

  const hasLocalEdits = Boolean(payload && text !== payload.polishedText);
  const latestTurn =
    payload && payload.rewriteTurns.length > 0
      ? payload.rewriteTurns[payload.rewriteTurns.length - 1]
      : null;

  const handleConfirm = async () => {
    if (busy || !text.trim()) return;
    setBusy(true);
    try {
      await desktopApi.popupConfirmInsert(text);
    } finally {
      setBusy(false);
    }
  };

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        if (guardOpen) {
          setGuardOpen(false);
          textareaRef.current?.focus();
        } else {
          requestCancel();
        }
      } else if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
        e.preventDefault();
        e.stopPropagation();
        void handleConfirm();
      } else if (e.key === "Alt" && !e.repeat) {
        setPeekOriginal(true);
      }
    };
    const onKeyUp = (e: KeyboardEvent) => {
      if (e.key === "Alt") {
        setPeekOriginal(false);
      }
    };
    const onBlur = () => setPeekOriginal(false);
    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("keyup", onKeyUp, true);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("keyup", onKeyUp, true);
      window.removeEventListener("blur", onBlur);
    };
  });

  const handleApplyInstruction = async (cmdText: string) => {
    const trimmed = cmdText.trim();
    if (!trimmed || busy) return;
    setBusy(true);
    setError(null);
    setShowQuickChips(false);
    try {
      const updated = await desktopApi.popupApplyRewriteInstruction(trimmed, text);
      setPayload(updated);
      setText(updated.activeText);
      setVersions((prev) => {
        const base =
          prev.length === 0
            ? [{ label: "初始润色稿", text }]
            : prev.slice(0, versionIdx + 1);
        const nextList = [...base, { label: trimmed, text: updated.activeText }];
        setVersionIdx(nextList.length - 1);
        return nextList;
      });
      setInstruction("");
      setShowDiff(false);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleToggleVoice = async () => {
    if (busy && !voiceActive) return;
    setError(null);
    if (!voiceActive) {
      try {
        const updated = await desktopApi.popupToggleVoiceInstruction(false, text);
        setPayload(updated);
        setVoiceActive(true);
      } catch (e) {
        setError(String(e));
      }
    } else {
      setBusy(true);
      try {
        const updated = await desktopApi.popupToggleVoiceInstruction(true, text);
        setPayload(updated);
        setText(updated.activeText);
        setVoiceActive(false);
        setShowDiff(false);
      } catch (e) {
        setVoiceActive(false);
        setError(String(e));
      } finally {
        setBusy(false);
      }
    }
  };

  const switchToVersion = (nextIdx: number) => {
    if (nextIdx < 0 || nextIdx >= versions.length) return;
    setVersionIdx(nextIdx);
    setText(versions[nextIdx].text);
  };

  const snapshotManualVersion = () => {
    if (!text.trim()) return;
    setVersions((prev) => {
      const nextList = [
        ...prev.slice(0, versionIdx + 1),
        { label: "手动微调", text },
      ];
      setVersionIdx(nextList.length - 1);
      return nextList;
    });
  };

  return (
    <div className="relative flex h-full w-full flex-col overflow-hidden bg-[#F5F5F7] text-slate-900">
      {/* Slim Context Strip (macOS titlebar already renders title & close button) */}
      <header
        ref={headerRef}
        className="flex shrink-0 items-center justify-between gap-2 px-3.5 pt-2.5 pb-2"
      >
        <div className="flex min-w-0 items-center gap-1.5">
          {payload?.originApp && (
            <span className="inline-flex max-w-[160px] items-center gap-1.5 truncate rounded-lg border border-slate-200/85 bg-white/90 px-2 py-0.5 text-[11.5px] font-medium text-slate-700 shadow-[0_1px_2px_rgba(15,23,42,0.03)]">
              {payload.originAppIconDataUrl && (
                <img
                  src={payload.originAppIconDataUrl}
                  alt=""
                  className="h-3.5 w-3.5 shrink-0 rounded-[3px] object-contain"
                />
              )}
              <span className="truncate">{payload.originApp}</span>
            </span>
          )}
          {versions.length > 1 && (
            <div className="inline-flex items-center gap-0.5 rounded-lg border border-slate-200/85 bg-white/90 px-1 py-0.5 text-[11px] text-slate-600">
              <button
                type="button"
                disabled={versionIdx <= 0}
                onClick={() => switchToVersion(versionIdx - 1)}
                aria-label="上一版"
                className="rounded p-0.5 hover:bg-slate-100 disabled:opacity-35"
              >
                <ChevronLeft className="h-3 w-3" />
              </button>
              <span className="max-w-[120px] truncate px-1 font-medium tabular-nums">
                {versionIdx + 1}/{versions.length} · {currentVersion?.label}
              </span>
              <button
                type="button"
                disabled={versionIdx >= versions.length - 1}
                onClick={() => switchToVersion(versionIdx + 1)}
                aria-label="下一版"
                className="rounded p-0.5 hover:bg-slate-100 disabled:opacity-35"
              >
                <ChevronRight className="h-3 w-3" />
              </button>
            </div>
          )}
        </div>

        <div className="flex shrink-0 items-center gap-1">
          {isDirty && (
            <button
              type="button"
              onClick={snapshotManualVersion}
              className="votype-press inline-flex h-6.5 items-center gap-1 rounded-lg border border-slate-200/85 bg-white px-2 text-[11px] font-medium text-slate-600 transition-colors hover:bg-slate-50"
              title="将当前手动微调保存为独立版本"
            >
              <History className="h-3 w-3" strokeWidth={1.9} />
              存为新版
            </button>
          )}
          {hasLocalEdits && payload && (
            <button
              type="button"
              onClick={() => {
                setText(payload.polishedText);
                setShowDiff(false);
              }}
              className="votype-press inline-flex h-6.5 items-center gap-1 rounded-lg px-2 text-[11px] font-medium text-slate-500 transition-colors hover:bg-white/80 hover:text-slate-800"
              title="还原到本轮初始润色文本"
            >
              <RotateCcw className="h-3 w-3" strokeWidth={1.9} />
              还原润色版
            </button>
          )}
          <button
            type="button"
            onClick={() => setShowDiff((v) => !v)}
            className={`votype-press inline-flex h-6.5 items-center gap-1.5 rounded-lg px-2 text-[11.5px] font-medium transition-colors ${
              showDiff
                ? "bg-blue-50 text-[#2563EB] ring-1 ring-blue-200/80"
                : "text-slate-600 hover:bg-white/90 hover:text-slate-900"
            }`}
          >
            <GitCompare className="h-3.5 w-3.5" strokeWidth={1.85} />
            {showDiff ? "返回编辑" : "原文对比"}
            {(diffStats.added > 0 || diffStats.removed > 0) && (
              <span className="inline-flex items-center gap-1 tabular-nums text-[10.5px]">
                {diffStats.added > 0 && (
                  <span className="text-emerald-600">+{diffStats.added}</span>
                )}
                {diffStats.removed > 0 && (
                  <span className="text-rose-500">-{diffStats.removed}</span>
                )}
              </span>
            )}
          </button>
        </div>
      </header>

      {/* Main Editor Card: Content Area + Dedicated Non-Overlapping Bottom Status Strip */}
      <div className="flex min-h-0 flex-1 flex-col px-3.5">
        <div
          className={`flex min-h-0 flex-1 flex-col overflow-hidden rounded-2xl border bg-white shadow-[0_1px_3px_rgba(15,23,42,0.04)] transition-colors ${
            peekOriginal
              ? "border-[#235DE2]/45 bg-[#F8FAFF]"
              : "border-slate-200/90 focus-within:border-[#235DE2] focus-within:ring-2 focus-within:ring-[#235DE2]/10"
          }`}
        >
          {/* Scrollable Text Body (always keeps bottom breathing room, ZERO floating overlays) */}
          <div className="relative min-h-0 flex-1 overflow-hidden">
            {/* Hidden exact-typography mirror (+1 guaranteed blank trailing line) for auto-resize */}
            <div
              ref={mirrorRef}
              aria-hidden="true"
              className="pointer-events-none invisible absolute top-0 right-0 left-0 -z-10 px-4 pt-3.5 pb-5 text-[14px] leading-[1.7] whitespace-pre-wrap break-words"
            >
              {mirrorText || " "}
              {"\n\u00A0"}
            </div>

            {peekOriginal && payload ? (
              <div className="h-full overflow-y-auto px-4 pt-3.5 pb-6 text-[14px] leading-[1.7] text-slate-700">
                <p className="whitespace-pre-wrap break-words">{payload.sourceText}</p>
              </div>
            ) : showDiff && payload ? (
              <div className="h-full overflow-y-auto px-4 pt-3.5 pb-6 text-[14px] leading-[1.7] text-slate-800 whitespace-pre-wrap break-words">
                {activeDiffChunks.map((chunk, i) => (
                  <span
                    key={i}
                    className={
                      chunk.kind === "delete"
                        ? "rounded bg-rose-100/90 px-0.5 text-rose-700 line-through"
                        : chunk.kind === "insert"
                          ? "rounded bg-emerald-100/90 px-0.5 text-emerald-800"
                          : "text-slate-800"
                    }
                  >
                    {chunk.text}
                  </span>
                ))}
              </div>
            ) : (
              <textarea
                ref={textareaRef}
                aria-label="待插入文本编辑区"
                value={text}
                onChange={(e) => setText(e.target.value)}
                placeholder="可直接修改文字，或在下方使用语音/指令改写…"
                className="h-full w-full resize-none border-0 bg-transparent px-4 pt-3.5 pb-6 text-[14px] leading-[1.7] text-slate-900 shadow-none outline-none focus:ring-0"
              />
            )}
          </div>

          {/* Dedicated Non-Overlapping Status Strip (text above can never collide with this bar) */}
          <div
            ref={statusBarRef}
            data-testid="popup-editor-status-bar"
            className={`flex shrink-0 items-center justify-between gap-2 border-t px-3.5 py-1.5 text-[11px] tabular-nums ${
              peekOriginal
                ? "border-blue-100 bg-blue-50/70 text-[#235DE2]"
                : "border-slate-100 bg-slate-50/55 text-slate-400"
            }`}
          >
            <div className="flex min-w-0 items-center gap-2">
              {peekOriginal ? (
                <span className="truncate font-medium">
                  正在预览原始听写 · 松开 ⌥ 返回编辑
                </span>
              ) : showDiff ? (
                <div className="inline-flex items-center gap-1">
                  <button
                    type="button"
                    onClick={() => setDiffBaseline("original")}
                    className={`rounded-md px-1.5 py-0.5 text-[10.5px] font-medium transition-colors ${
                      diffBaseline === "original"
                        ? "bg-white text-slate-800 shadow-xs"
                        : "text-slate-500 hover:text-slate-800"
                    }`}
                  >
                    对照最初原稿
                  </button>
                  <button
                    type="button"
                    disabled={versionIdx <= 0}
                    onClick={() => setDiffBaseline("previous")}
                    className={`rounded-md px-1.5 py-0.5 text-[10.5px] font-medium transition-colors disabled:opacity-40 ${
                      diffBaseline === "previous"
                        ? "bg-white text-slate-800 shadow-xs"
                        : "text-slate-500 hover:text-slate-800"
                    }`}
                  >
                    对照上一版
                  </button>
                </div>
              ) : (
                <span className="truncate">按住 ⌥ 预览原文</span>
              )}
            </div>

            <div className="flex shrink-0 items-center gap-2">
              {latestTurn && !peekOriginal && (
                <span className="max-w-[160px] truncate text-[#2563EB]/85">
                  已按「{latestTurn[0]}」改写
                </span>
              )}
              <span>{displayText.length} 字</span>
            </div>
          </div>
        </div>
      </div>

      {/* Compact Single-Row Rewrite Command Bar (Quick presets expand cleanly on demand) */}
      <div ref={commandDockRef} className="shrink-0 space-y-2 px-3.5 pt-2.5">
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={() => void handleToggleVoice()}
            disabled={busy && !voiceActive}
            className={`votype-press inline-flex h-8 shrink-0 items-center gap-1.5 rounded-xl px-2.5 text-[12px] font-medium text-white transition-colors ${
              voiceActive
                ? "bg-rose-600 hover:bg-rose-700"
                : "bg-slate-900 hover:bg-slate-800"
            }`}
          >
            {voiceActive ? (
              <>
                <span className="relative flex h-2 w-2">
                  <span className="absolute inline-flex h-full w-full animate-ping rounded-full bg-white/80" />
                  <span className="relative inline-flex h-2 w-2 rounded-full bg-white" />
                </span>
                <Square className="h-2.5 w-2.5 fill-current" />
                说完改写
              </>
            ) : (
              <>
                <Mic className="h-3.5 w-3.5" strokeWidth={1.9} />
                语音改写
              </>
            )}
          </button>

          <div className="flex h-8 min-w-0 flex-1 items-center rounded-xl border border-slate-200/90 bg-white pl-3 pr-1 transition-colors focus-within:border-[#235DE2] focus-within:ring-2 focus-within:ring-[#235DE2]/10">
            <input
              type="text"
              value={instruction}
              onChange={(e) => setInstruction(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.metaKey && !e.ctrlKey) {
                  e.preventDefault();
                  void handleApplyInstruction(instruction);
                }
              }}
              placeholder="输入改写指令，回车执行…"
              className="h-full min-w-0 flex-1 border-0 bg-transparent text-[12px] text-slate-800 outline-none placeholder:text-slate-400 focus:ring-0"
            />
            {(busy || instruction.trim()) && (
              <button
                type="button"
                disabled={busy || !instruction.trim()}
                onClick={() => void handleApplyInstruction(instruction)}
                className="votype-press inline-flex h-6 w-6 shrink-0 items-center justify-center rounded-lg text-[#2563EB] transition-colors hover:bg-blue-50 disabled:opacity-45"
                title="执行指令"
                aria-label="执行文字改写指令"
              >
                {busy ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <Send className="h-3.5 w-3.5" strokeWidth={2} />
                )}
              </button>
            )}
          </div>

          <button
            type="button"
            aria-expanded={showQuickChips}
            onClick={() => setShowQuickChips((v) => !v)}
            className={`votype-press inline-flex h-8 shrink-0 items-center gap-1 rounded-xl border px-2.5 text-[11.5px] font-medium transition-colors ${
              showQuickChips
                ? "border-blue-200 bg-blue-50 text-[#2563EB]"
                : "border-slate-200/90 bg-white text-slate-600 hover:bg-slate-50 hover:text-slate-900"
            }`}
            title="展开常用快捷改写指令"
          >
            <Sparkles className="h-3 w-3" strokeWidth={1.9} />
            快捷
          </button>
        </div>

        {showQuickChips && (
          <div className="flex flex-wrap items-center gap-1.5">
            {QUICK_INSTRUCTIONS.map((chip) => (
              <button
                key={chip}
                type="button"
                disabled={busy}
                onClick={() => void handleApplyInstruction(chip)}
                className="votype-press rounded-full border border-slate-200/90 bg-white px-2.5 py-0.5 text-[11px] font-medium text-slate-600 transition-colors hover:border-blue-300 hover:bg-blue-50 hover:text-[#2563EB] disabled:opacity-50"
              >
                {chip}
              </button>
            ))}
          </div>
        )}

        {error && (
          <div className="rounded-lg bg-rose-50 px-2.5 py-1 text-[11px] text-rose-700">
            {error}
          </div>
        )}
      </div>

      {/* Minimal Action Footer (switches in-place to Pencil Guard when cancelling dirty edits) */}
      <footer ref={footerRef} className="shrink-0 px-3.5 pt-2.5 pb-3 text-xs">
        {guardOpen ? (
          <PencilGuardBar
            message="已手动修改文本，确定放弃并关闭吗？"
            discardLabel="放弃并关闭"
            keepLabel="继续编辑"
            onDiscard={() => void desktopApi.popupCancelEdit()}
            onKeepEditing={() => {
              setGuardOpen(false);
              textareaRef.current?.focus();
            }}
          />
        ) : (
          <div className="flex items-center justify-between gap-2">
            <span className="truncate text-[11px] text-slate-400">
              {voiceActive ? "正在听取语音改写指令…" : ""}
            </span>
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={requestCancel}
                className="votype-press inline-flex h-8 items-center gap-1.5 rounded-lg border border-slate-200/90 bg-white px-3 text-[12px] font-medium text-slate-600 transition-colors hover:bg-slate-50"
              >
                <span>取消</span>
                <kbd className="votype-kbd-sm">Esc</kbd>
              </button>
              <button
                type="button"
                disabled={busy || !text.trim()}
                onClick={() => void handleConfirm()}
                className="votype-press inline-flex h-8 items-center gap-1.5 rounded-lg bg-[#2563EB] px-3.5 text-[12px] font-semibold text-white transition-colors hover:bg-[#1D4ED8] disabled:opacity-50"
              >
                <Check className="h-3.5 w-3.5" strokeWidth={2.2} />
                <span>确认插入</span>
                <kbd className="rounded border border-white/25 bg-white/15 px-1 text-[10px] font-medium text-white/95">
                  ⌘↵
                </kbd>
              </button>
            </div>
          </div>
        )}
      </footer>
    </div>
  );
}
