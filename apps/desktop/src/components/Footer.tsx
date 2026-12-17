import {
  Cpu,
  Mic,
  PanelLeftClose,
  PanelLeftOpen,
  Sparkles,
  Square,
} from "lucide-react";
import type {
  AppSettings,
  BootstrapState,
  DictationEventPayload,
} from "../types";
import { SelectField } from "./ui/Primitives";
import { PipelinePathPopover } from "./ui/PipelinePathPopover";

interface Props {
  bootstrap: BootstrapState;
  sidebarCollapsed: boolean;
  liveEvent: DictationEventPayload | null;
  onToggleSidebar: () => void;
  onPatchSettings: (patch: Partial<AppSettings>) => void;
  onToggleDictation: () => void;
}

function mapFooterToken(raw: string): string {
  const l = raw.trim().toLowerCase();
  if (l === "fn" || l === "function" || l === "globe") return "fn";
  if (l === "left_option" || l === "left_opt" || l === "left_alt") return "左⌥";
  if (l === "right_option" || l === "right_opt" || l === "right_alt") return "右⌥";
  if (l === "left_command" || l === "left_cmd" || l === "left_win") return "左⌘";
  if (l === "right_command" || l === "right_cmd" || l === "right_win") return "右⌘";
  if (l === "left_control" || l === "left_ctrl") return "左⌃";
  if (l === "right_control" || l === "right_ctrl") return "右⌃";
  if (l === "left_shift") return "左⇧";
  if (l === "right_shift") return "右⇧";
  if (l === "option" || l === "alt") return "⌥";
  if (l === "command" || l === "cmd" || l === "super") return "⌘";
  if (l === "control" || l === "ctrl") return "⌃";
  if (l === "shift") return "⇧";
  if (l === "eisuu") return "英数";
  if (l === "kana") return "かな";
  if (l === "space") return "Space";
  return raw.trim().toUpperCase();
}

function shortcutTokens(raw: string): string[] {
  const trimmed = raw.trim().toLowerCase();
  if (trimmed.startsWith("double_")) {
    const rest = trimmed.slice("double_".length);
    return [mapFooterToken(rest), "×2"];
  }
  return raw
    .split("+")
    .map((p) => p.trim())
    .filter(Boolean)
    .map(mapFooterToken);
}

export function Footer({
  bootstrap,
  sidebarCollapsed,
  liveEvent,
  onToggleSidebar,
  onPatchSettings,
  onToggleDictation,
}: Props) {
  const { settings, models } = bootstrap;
  const asrModels = models.filter((m) => m.descriptor.role === "asr");
  const llmModels = models.filter((m) => m.descriptor.role === "llm");
  const activeLlm = llmModels.find(
    (m) => m.descriptor.id === settings.activeLlmModelId
  );
  const isRecording = liveEvent?.phase === "recording";
  const isProcessing =
    liveEvent?.phase === "transcribing" || liveEvent?.phase === "polishing";

  return (
    <footer className="votype-glass-footer flex h-11 shrink-0 items-center justify-between border-t border-[var(--border-hairline)] px-3 text-xs text-slate-600 select-none">
      {/* Left: Sidebar Toggle + Quick ASR & Unified LLM Switchers */}
      <div className="flex min-w-0 items-center gap-2">
        <button
          type="button"
          onClick={onToggleSidebar}
          aria-label={sidebarCollapsed ? "展开侧边栏" : "收起侧边栏"}
          className="votype-press flex h-7 w-7 items-center justify-center rounded-lg text-slate-500 hover:bg-slate-100 hover:text-slate-900"
        >
          {sidebarCollapsed ? (
            <PanelLeftOpen className="h-[15px] w-[15px]" strokeWidth={1.85} />
          ) : (
            <PanelLeftClose className="h-[15px] w-[15px]" strokeWidth={1.85} />
          )}
        </button>

        <div className="h-3.5 w-px bg-slate-200" />

        <SelectField
          compact
          aria-label="底栏快速切换语音识别模型"
          value={settings.activeAsrModelId}
          onChange={(e) => onPatchSettings({ activeAsrModelId: e.target.value })}
          leadingIcon={
            <Cpu className="h-3.5 w-3.5 text-emerald-600" strokeWidth={2} />
          }
          className="max-w-[195px] bg-slate-50/70"
        >
          {asrModels.map((m) => (
            <option key={m.descriptor.id} value={m.descriptor.id}>
              {m.descriptor.displayName}
            </option>
          ))}
        </SelectField>

        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={() =>
              onPatchSettings({ polishEnabled: !settings.polishEnabled })
            }
            title="开关润色后处理"
            className={`votype-press inline-flex h-7 items-center gap-1 rounded-lg px-2 text-[11px] font-medium ${
              settings.polishEnabled
                ? "bg-gradient-to-b from-[#2f6df0] to-[#235de2] text-white shadow-[0_1px_2.5px_rgba(35,93,226,0.3),inset_0_1px_0_rgba(255,255,255,0.24)] hover:from-[#2660e0] hover:to-[#1b4bc0]"
                : "border border-slate-200 bg-slate-100/90 text-slate-500 hover:text-slate-700"
            }`}
          >
            <Sparkles className="h-3 w-3" strokeWidth={2} />
            润色
          </button>

          <SelectField
            compact
            aria-label="底栏快速切换润色模型"
            value={settings.activeLlmModelId}
            disabled={!settings.polishEnabled}
            onChange={(e) => onPatchSettings({ activeLlmModelId: e.target.value })}
            className="max-w-[200px] bg-slate-50/70"
          >
            {llmModels.map((m) => (
              <option key={m.descriptor.id} value={m.descriptor.id}>
                {m.descriptor.displayName}
              </option>
            ))}
          </SelectField>

          {settings.polishEnabled && activeLlm?.skipCloudPreRouter && (
            <span className="hidden rounded-md bg-blue-50 px-1.5 py-0.5 text-[10.5px] font-medium text-[#2563EB] xl:inline">
              本地直出
            </span>
          )}
        </div>
      </div>

      {/* Right: Data Route Badge + Live Shortcut Trigger + Memory Footnote */}
      <div className="flex shrink-0 items-center gap-2.5">
        <PipelinePathPopover bootstrap={bootstrap} />
        <button
          type="button"
          onClick={onToggleDictation}
          disabled={isProcessing}
          className={`votype-press inline-flex h-7 items-center gap-1.5 rounded-lg px-2.5 text-[11.5px] font-medium disabled:opacity-60 ${
            isRecording
              ? "bg-rose-600 text-white shadow-xs hover:bg-rose-700"
              : isProcessing
                ? "bg-blue-50 text-[#2563EB]"
                : "bg-gradient-to-b from-slate-800 to-slate-950 text-white shadow-[0_1px_3px_rgba(15,23,42,0.22),inset_0_1px_0_rgba(255,255,255,0.16)] hover:from-slate-700 hover:to-slate-900"
          }`}
        >
          {isRecording ? (
            <>
              <Square className="h-2.5 w-2.5 fill-current" />
              停止录音
            </>
          ) : isProcessing ? (
            <>
              <Mic className="h-3 w-3 animate-pulse" />
              {liveEvent?.phase === "polishing" ? "润色中…" : "识别中…"}
            </>
          ) : (
            <>
              <span
                className={`h-1.5 w-1.5 rounded-full ${
                  bootstrap.shortcutStatus.dictateRegistered
                    ? "bg-emerald-400"
                    : "bg-amber-400"
                }`}
              />
              <span>试录</span>
              <span className="inline-flex items-center gap-[3px]">
                {shortcutTokens(settings.dictateShortcut).map((tok, idx) => (
                  <kbd
                    key={`${tok}-${idx}`}
                    className="inline-flex h-[17px] min-w-[17px] items-center justify-center rounded-[4px] border border-white/15 bg-white/12 px-1 font-sans text-[10px] font-medium leading-none text-white/90"
                  >
                    {tok}
                  </kbd>
                ))}
              </span>
            </>
          )}
        </button>

        <span className="tabular-nums hidden text-[11px] font-medium text-slate-400 sm:inline">
          v{bootstrap.version} · {bootstrap.rssMib.toFixed(0)} MiB
        </span>
      </div>
    </footer>
  );
}
