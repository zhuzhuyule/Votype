import { useEffect, useRef, useState } from "react";
import { AlertTriangle, CheckCircle2, Info, RotateCcw } from "lucide-react";

export interface WorkspaceToastState {
  id: number;
  message: string;
  tone?: "success" | "info" | "warning";
  undoLabel?: string;
  onUndo?: () => void | Promise<void>;
}

/**
 * Centered floating confirmation & undo toast anchored over the active workspace:
 * - Pauses auto-dismiss while hovered or focused.
 * - Captures ⌘Z / Ctrl+Z (when no text input is focused) to run `onUndo` immediately.
 */
export function FeedbackToast({
  toast,
  onDismiss,
}: {
  toast: WorkspaceToastState | null;
  onDismiss: () => void;
}) {
  const [paused, setPaused] = useState(false);
  const onDismissRef = useRef(onDismiss);
  onDismissRef.current = onDismiss;

  useEffect(() => {
    if (!toast || paused) return;
    const ms = toast.onUndo ? 6000 : 3200;
    const timer = window.setTimeout(() => onDismissRef.current(), ms);
    return () => window.clearTimeout(timer);
  }, [toast, paused]);

  useEffect(() => {
    if (!toast?.onUndo) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (!(e.metaKey || e.ctrlKey) || e.shiftKey || e.altKey) return;
      if (e.key.toLowerCase() !== "z") return;
      const tag = (document.activeElement?.tagName ?? "").toLowerCase();
      if (tag === "input" || tag === "textarea" || tag === "select") return;
      e.preventDefault();
      const undo = toast.onUndo;
      onDismissRef.current();
      void undo?.();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [toast]);

  if (!toast) return null;

  const tone = toast.tone ?? "success";
  const Icon =
    tone === "warning"
      ? AlertTriangle
      : tone === "info"
        ? Info
        : CheckCircle2;
  const toneCls =
    tone === "warning"
      ? "border-amber-200/90 text-amber-900"
      : tone === "info"
        ? "border-slate-200/90 text-slate-700"
        : "border-emerald-200/80 text-slate-800";
  const iconCls =
    tone === "warning"
      ? "text-amber-600"
      : tone === "info"
        ? "text-[var(--accent)]"
        : "text-emerald-600";

  return (
    <div
      role="status"
      aria-live="polite"
      className="pointer-events-none sticky bottom-4 z-40 mt-4 flex justify-center px-4"
    >
      <div
        onMouseEnter={() => setPaused(true)}
        onMouseLeave={() => setPaused(false)}
        onFocus={() => setPaused(true)}
        onBlur={() => setPaused(false)}
        className={`animate-modal-enter pointer-events-auto inline-flex items-center gap-2.5 rounded-xl border bg-white/95 px-3.5 py-2 text-[12.5px] font-medium shadow-[0_12px_32px_-10px_rgba(15,23,42,0.22),0_0_0_1px_rgba(15,23,42,0.04)] backdrop-blur-md ${toneCls}`}
      >
        <Icon className={`h-4 w-4 shrink-0 ${iconCls}`} strokeWidth={2} />
        <span className="max-w-[360px] truncate">{toast.message}</span>
        {toast.onUndo && (
          <button
            type="button"
            onClick={() => {
              const undo = toast.onUndo;
              onDismiss();
              void undo?.();
            }}
            className="votype-press inline-flex cursor-pointer items-center gap-1 rounded-lg bg-[var(--accent-soft)] px-2 py-1 text-[11.5px] font-semibold text-[var(--accent)] hover:brightness-95"
          >
            <RotateCcw className="h-3 w-3" strokeWidth={2.1} />
            <span>{toast.undoLabel ?? "撤销"}</span>
            <kbd className="votype-kbd-sm ml-0.5 text-[9.5px]">⌘Z</kbd>
          </button>
        )}
      </div>
    </div>
  );
}
