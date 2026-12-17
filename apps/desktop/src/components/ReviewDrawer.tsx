import { useCallback, useEffect, useState } from "react";
import { Check, Copy, GitCompare, Loader2, Mic, Sparkles, X } from "lucide-react";
import type { ReviewSession } from "../types";
import { PencilGuardBar } from "./ui/PencilGuardBar";

interface Props {
  session: ReviewSession;
  onClose: () => void;
  onVoiceRewrite: (instruction: string, currentText: string) => Promise<void>;
}

const PRESET_INSTRUCTIONS = ["更简洁", "更正式书面", "分点整理"];

export function ReviewDrawer({ session, onClose, onVoiceRewrite }: Props) {
  const [editedText, setEditedText] = useState(session.activeText);
  const [selectedModelId, setSelectedModelId] = useState(
    session.candidates[0]?.modelId ?? ""
  );
  const [instruction, setInstruction] = useState("");
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState(false);
  const [guardOpen, setGuardOpen] = useState(false);

  const isDirty = editedText !== session.activeText;

  // Sync textarea whenever backend returns a new activeText after rewrite!
  useEffect(() => {
    setEditedText(session.activeText);
    setGuardOpen(false);
  }, [session.activeText]);

  const requestClose = useCallback(() => {
    if (isDirty) {
      setGuardOpen(true);
      return;
    }
    onClose();
  }, [isDirty, onClose]);

  // Esc key cleanly closes (or opens in-place Pencil Guard if edits exist)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        if (guardOpen) {
          setGuardOpen(false);
        } else {
          requestClose();
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [guardOpen, requestClose]);

  const selectedCandidate =
    session.candidates.find((c) => c.modelId === selectedModelId) ??
    session.candidates[0];

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(editedText);
    } catch {
      // headless jsdom safe
    }
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  };

  const handleRewriteSubmit = async (cmd?: string) => {
    const trimmed = (cmd ?? instruction).trim();
    if (!trimmed || busy) return;
    setBusy(true);
    try {
      await onVoiceRewrite(trimmed, editedText);
      setInstruction("");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      className="animate-backdrop-fade fixed inset-0 z-50 flex items-center justify-center bg-slate-900/25 p-4 backdrop-blur-[3px]"
      role="dialog"
      aria-label="按需复核与多模型对比"
      onClick={(e) => {
        if (e.target === e.currentTarget) requestClose();
      }}
    >
      <div className="animate-modal-enter votype-glass-modal flex max-h-[86vh] w-full max-w-2xl flex-col overflow-hidden rounded-2xl border border-white/70">
        <div className="flex items-center justify-between border-b border-slate-100 px-5 py-3.5">
          <div className="flex items-center gap-2">
            <GitCompare className="h-4 w-4 text-[#2563EB]" strokeWidth={2} />
            <h2 className="text-[14px] font-semibold tracking-[-0.01em] text-slate-900">
              按需复核 · 单篇 Diff 与多模型对比
            </h2>
          </div>
          <button
            type="button"
            onClick={requestClose}
            className="votype-press flex h-7 w-7 items-center justify-center rounded-lg text-slate-400 hover:bg-slate-100 hover:text-slate-700"
            aria-label="关闭复核窗口"
          >
            <X className="h-4 w-4" strokeWidth={2} />
          </button>
        </div>

        <div className="min-h-0 flex-1 space-y-4 overflow-y-auto overscroll-contain p-5">
          {/* Model Candidate Comparison */}
          <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
            {session.candidates.map((cand) => {
              const active = cand.modelId === selectedModelId;
              return (
                <button
                  key={cand.modelId}
                  type="button"
                  onClick={() => {
                    setSelectedModelId(cand.modelId);
                    setEditedText(cand.outputText);
                  }}
                  className={`votype-press rounded-xl border p-3 text-left ${
                    active
                      ? "border-[#2563EB] bg-blue-50/35"
                      : "border-slate-200/80 bg-white hover:border-slate-300"
                  }`}
                >
                  <div className="flex items-center justify-between text-xs">
                    <span className="font-semibold text-slate-900">
                      {cand.modelLabel}
                    </span>
                    <span className="tabular-nums text-[11px] text-slate-400">
                      {cand.latencyMs} ms
                    </span>
                  </div>
                  <p className="mt-1.5 line-clamp-2 text-[12px] leading-relaxed text-slate-600">
                    {cand.outputText}
                  </p>
                </button>
              );
            })}
          </div>

          {/* Character-level Diff preview */}
          {selectedCandidate && (
            <div className="rounded-xl bg-slate-50/90 p-3.5 ring-1 ring-slate-200/70">
              <div className="mb-1.5 text-[11px] font-medium text-slate-500">
                字符级 Diff（对比原始听写）
              </div>
              <div className="text-[13.5px] leading-relaxed text-slate-800">
                {selectedCandidate.diffChunks.map((chunk, i) => {
                  if (chunk.kind === "delete") {
                    return (
                      <span
                        key={i}
                        className="rounded bg-rose-100/90 px-0.5 text-rose-700 line-through"
                      >
                        {chunk.text}
                      </span>
                    );
                  }
                  if (chunk.kind === "insert") {
                    return (
                      <span
                        key={i}
                        className="rounded bg-emerald-100/90 px-0.5 text-emerald-800"
                      >
                        {chunk.text}
                      </span>
                    );
                  }
                  return <span key={i}>{chunk.text}</span>;
                })}
              </div>
            </div>
          )}

          {/* Direct editable final text */}
          <div>
            <div className="mb-1.5 flex items-center justify-between text-xs">
              <label className="font-medium text-slate-600">
                最终文本（可直接编辑）
              </label>
              <span className="tabular-nums text-[11px] text-slate-400">
                {editedText.length} 字
              </span>
            </div>
            <textarea
              aria-label="最终润色文本"
              value={editedText}
              onChange={(e) => setEditedText(e.target.value)}
              rows={4}
              className="w-full rounded-xl border border-slate-200/90 bg-white p-3 text-[13.5px] leading-relaxed text-slate-900 transition-colors"
            />
          </div>

          {/* Quick preset chips + In-window rewrite bar */}
          <div className="space-y-2">
            <div className="flex flex-wrap items-center gap-1.5">
              {PRESET_INSTRUCTIONS.map((chip) => (
                <button
                  key={chip}
                  type="button"
                  disabled={busy}
                  onClick={() => void handleRewriteSubmit(chip)}
                  className="votype-press rounded-full border border-slate-200/90 bg-slate-50 px-2.5 py-0.5 text-[11px] font-medium text-slate-600 hover:border-blue-300 hover:bg-blue-50 hover:text-[#2563EB] disabled:opacity-50"
                >
                  {chip}
                </button>
              ))}
            </div>

            <div className="flex items-center gap-2 rounded-xl border border-slate-200/90 bg-slate-50/70 p-1.5 focus-within:border-[#2563EB] focus-within:bg-white focus-within:ring-2 focus-within:ring-[#2563EB]/15">
              <Mic className="ml-2 h-4 w-4 shrink-0 text-[#2563EB]" strokeWidth={1.85} />
              <input
                type="text"
                value={instruction}
                onChange={(e) => setInstruction(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    void handleRewriteSubmit();
                  }
                }}
                placeholder="输入改写指令，例如：改成更正式的邮件语气（回车执行）"
                className="w-full border-0 bg-transparent text-xs text-slate-800 shadow-none outline-none placeholder:text-slate-400 focus:ring-0"
              />
              <button
                type="button"
                disabled={busy || !instruction.trim()}
                onClick={() => void handleRewriteSubmit()}
                className="votype-press inline-flex h-7 shrink-0 items-center gap-1 rounded-lg bg-slate-900 px-3 text-[11.5px] font-medium text-white hover:bg-slate-800 disabled:opacity-45"
              >
                {busy ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <Sparkles className="h-3.5 w-3.5" strokeWidth={1.85} />
                )}
                应用改写
              </button>
            </div>
          </div>
        </div>

        <div className="border-t border-slate-100 bg-slate-50/70 px-5 py-3">
          {guardOpen ? (
            <PencilGuardBar
              message="复核正文有尚未复制或保存的手动修改，确定关闭吗？"
              discardLabel="放弃并关闭"
              keepLabel="继续编辑"
              onDiscard={onClose}
              onKeepEditing={() => setGuardOpen(false)}
            />
          ) : (
            <div className="flex items-center justify-between">
              <span className="text-xs text-slate-500">
                改写轮次：
                <strong className="tabular-nums text-slate-800">
                  {session.rewriteTurns.length}
                </strong>
              </span>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={handleCopy}
                  className="votype-press inline-flex h-8 items-center gap-1.5 rounded-lg border border-slate-200/90 bg-white px-3 text-xs font-medium text-slate-700 hover:bg-slate-50"
                >
                  {copied ? (
                    <Check className="h-3.5 w-3.5 text-emerald-600" />
                  ) : (
                    <Copy className="h-3.5 w-3.5" />
                  )}
                  {copied ? "已复制" : "复制结果"}
                </button>
                <button
                  type="button"
                  onClick={onClose}
                  className="votype-press h-8 rounded-lg bg-[#2563EB] px-4 text-xs font-medium text-white hover:bg-[#1D4ED8]"
                >
                  完成复核
                </button>
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
