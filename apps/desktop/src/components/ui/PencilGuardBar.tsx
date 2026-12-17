import { AlertTriangle } from "lucide-react";

/**
 * In-place unsaved-edit guard ("防误关保护条"):
 * Replaces modal/form footer controls in-place instead of stacking a second dialog,
 * keeping the textarea mounted so cursor position and native undo stack stay intact.
 */
export function PencilGuardBar({
  message = "还有未保存的修改，确定放弃吗？",
  discardLabel = "放弃修改",
  keepLabel = "继续编辑",
  onDiscard,
  onKeepEditing,
}: {
  message?: string;
  discardLabel?: string;
  keepLabel?: string;
  onDiscard: () => void;
  onKeepEditing: () => void;
}) {
  return (
    <div
      role="alert"
      className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-amber-200/90 bg-amber-50/90 px-3.5 py-2.5 text-[12.5px] text-amber-950"
    >
      <div className="flex items-center gap-2 font-medium">
        <AlertTriangle
          className="h-4 w-4 shrink-0 text-amber-600"
          strokeWidth={2}
        />
        <span>{message}</span>
      </div>
      <div className="flex items-center gap-2">
        <button
          type="button"
          onClick={onDiscard}
          className="votype-press h-7 cursor-pointer rounded-lg border border-amber-300/90 bg-white px-2.5 text-[11.5px] font-medium text-amber-900 hover:bg-amber-100/60"
        >
          {discardLabel}
        </button>
        <button
          type="button"
          onClick={onKeepEditing}
          className="votype-press h-7 cursor-pointer rounded-lg bg-[var(--accent)] px-3 text-[11.5px] font-semibold text-white hover:bg-[var(--accent-hover)]"
        >
          {keepLabel}
        </button>
      </div>
    </div>
  );
}
