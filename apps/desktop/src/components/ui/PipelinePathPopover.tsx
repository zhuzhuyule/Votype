import { useEffect, useRef, useState } from "react";
import {
  ChevronUp,
  Cloud,
  Cpu,
  Mic,
  Send,
  ShieldCheck,
  Sparkles,
} from "lucide-react";
import { desktopApi } from "../../api";
import type { BootstrapState, ResolvedModelEntry } from "../../types";

type RouteTier = "local" | "system" | "online" | "off";

function classifyModel(entry: ResolvedModelEntry | undefined): RouteTier {
  if (!entry) return "local";
  const rt = entry.descriptor.runtime;
  if (rt === "online_asr" || rt === "online_llm") return "online";
  if (rt === "apple_speech" || rt === "apple_intelligence") return "system";
  return "local";
}

function tierBadge(tier: RouteTier, forcedLocal: boolean) {
  if (forcedLocal && tier === "online") {
    return {
      label: "本次改用本机",
      cls: "bg-emerald-50 text-emerald-700 ring-1 ring-emerald-200/80",
    };
  }
  if (tier === "off") {
    return {
      label: "已关闭",
      cls: "bg-slate-100 text-slate-500 ring-1 ring-slate-200/70",
    };
  }
  if (tier === "online") {
    return {
      label: "在线服务",
      cls: "bg-amber-50 text-amber-800 ring-1 ring-amber-200/80",
    };
  }
  if (tier === "system") {
    return {
      label: "系统端侧",
      cls: "bg-sky-50 text-sky-700 ring-1 ring-sky-200/80",
    };
  }
  return {
    label: "本机离线",
    cls: "bg-emerald-50 text-emerald-700 ring-1 ring-emerald-200/80",
  };
}

/**
 * Persistent bottom-bar data-route badge + expandable 4-step pipeline card
 * (收音 -> 识别 -> 润色 -> 上屏) with one-shot "本次用本机" override.
 */
export function PipelinePathPopover({
  bootstrap,
}: {
  bootstrap: BootstrapState;
}) {
  const { settings, models } = bootstrap;
  const [open, setOpen] = useState(false);
  const [forceLocalOnce, setForceLocalOnce] = useState(false);
  const wrapRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    void desktopApi.getForceLocalOnce().then(setForceLocalOnce);
    let unlisten: (() => void) | null = null;
    void desktopApi.listenForceLocalOnce(setForceLocalOnce).then((fn) => {
      unlisten = fn;
    });
    return () => {
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    if (!open) return;
    const onDocDown = (e: MouseEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    const onEsc = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    document.addEventListener("mousedown", onDocDown);
    window.addEventListener("keydown", onEsc);
    return () => {
      document.removeEventListener("mousedown", onDocDown);
      window.removeEventListener("keydown", onEsc);
    };
  }, [open]);

  const activeAsr = models.find(
    (m) => m.descriptor.id === settings.activeAsrModelId
  );
  const activeLlm = models.find(
    (m) => m.descriptor.id === settings.activeLlmModelId
  );

  const asrTier = classifyModel(activeAsr);
  const llmTier: RouteTier = settings.polishEnabled
    ? classifyModel(activeLlm)
    : "off";
  const hasOnline = asrTier === "online" || llmTier === "online";
  const hasSystem = asrTier === "system" || llmTier === "system";

  const pillMeta = forceLocalOnce
    ? {
        label: "本次已降级本机",
        dot: "bg-emerald-500",
        cls: "border-emerald-200/90 bg-emerald-50/90 text-emerald-700 hover:bg-emerald-100/70",
      }
    : hasOnline
      ? {
          label: "含在线步骤",
          dot: "bg-amber-500",
          cls: "border-amber-200/90 bg-amber-50/90 text-amber-800 hover:bg-amber-100/70",
        }
      : hasSystem
        ? {
            label: "含系统端侧",
            dot: "bg-sky-500",
            cls: "border-sky-200/90 bg-sky-50/90 text-sky-700 hover:bg-sky-100/70",
          }
        : {
            label: "纯本机",
            dot: "bg-emerald-500",
            cls: "border-emerald-200/80 bg-emerald-50/80 text-emerald-700 hover:bg-emerald-100/70",
          };

  const handleToggleForceLocal = async () => {
    const next = await desktopApi.setForceLocalOnce(!forceLocalOnce);
    setForceLocalOnce(next);
  };

  const asrBadge = tierBadge(asrTier, forceLocalOnce);
  const llmBadge = tierBadge(llmTier, forceLocalOnce);

  return (
    <div ref={wrapRef} className="relative shrink-0">
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
        aria-label="查看数据去向与四步处理路径"
        title="点击查看四步处理路径（收音 → 识别 → 润色 → 上屏）与隐私去向"
        className={`votype-press inline-flex h-7 cursor-pointer items-center gap-1.5 rounded-lg border px-2 text-[11px] font-medium transition-colors ${pillMeta.cls}`}
      >
        <span className={`h-1.5 w-1.5 rounded-full ${pillMeta.dot}`} />
        <span>{pillMeta.label}</span>
        <ChevronUp
          className={`h-3 w-3 opacity-70 transition-transform ${
            open ? "rotate-180" : ""
          }`}
          strokeWidth={2}
        />
      </button>

      {open && (
        <div
          role="dialog"
          aria-label="四步处理路径与数据去向"
          className="animate-modal-enter votype-glass-modal absolute right-0 bottom-full z-50 mb-2 w-[348px] rounded-[14px] border border-slate-200/85 p-3.5 text-left text-xs text-slate-700"
        >
          <div className="flex items-center justify-between border-b border-slate-100 pb-2.5">
            <div className="flex items-center gap-1.5 font-semibold text-slate-900">
              {hasOnline && !forceLocalOnce ? (
                <Cloud className="h-3.5 w-3.5 text-amber-600" strokeWidth={2} />
              ) : (
                <ShieldCheck
                  className="h-3.5 w-3.5 text-emerald-600"
                  strokeWidth={2}
                />
              )}
              <span>当前四步处理路径</span>
            </div>
            <span className="text-[10.5px] text-slate-400">
              {settings.privacyRedactionEnabled
                ? "隐私脱敏已开启"
                : "隐私脱敏已关闭"}
            </span>
          </div>

          <ol className="mt-2.5 space-y-2">
            <li className="flex items-center justify-between gap-2 rounded-lg bg-slate-50/85 px-2.5 py-2">
              <div className="flex min-w-0 items-center gap-2">
                <Mic className="h-3.5 w-3.5 shrink-0 text-slate-500" />
                <div className="min-w-0">
                  <div className="font-medium text-slate-800">1. 收音采集</div>
                  <div className="truncate text-[11px] text-slate-500">
                    {settings.preferredMicDevice ?? "系统默认麦克风"} ·{" "}
                    {settings.prerollEnabled ? "250ms 防吞首字" : "直录"}
                  </div>
                </div>
              </div>
              <span className="shrink-0 rounded-full bg-emerald-50 px-2 py-0.5 text-[10px] font-medium text-emerald-700 ring-1 ring-emerald-200/70">
                仅内存缓冲
              </span>
            </li>

            <li className="flex items-center justify-between gap-2 rounded-lg bg-slate-50/85 px-2.5 py-2">
              <div className="flex min-w-0 items-center gap-2">
                <Cpu className="h-3.5 w-3.5 shrink-0 text-slate-500" />
                <div className="min-w-0">
                  <div className="font-medium text-slate-800">2. 语音识别</div>
                  <div className="truncate text-[11px] text-slate-500">
                    {activeAsr?.descriptor.displayName ?? settings.activeAsrModelId}
                  </div>
                </div>
              </div>
              <span
                className={`shrink-0 rounded-full px-2 py-0.5 text-[10px] font-medium ${asrBadge.cls}`}
              >
                {asrBadge.label}
              </span>
            </li>

            <li className="flex items-center justify-between gap-2 rounded-lg bg-slate-50/85 px-2.5 py-2">
              <div className="flex min-w-0 items-center gap-2">
                <Sparkles className="h-3.5 w-3.5 shrink-0 text-slate-500" />
                <div className="min-w-0">
                  <div className="font-medium text-slate-800">3. 智能润色</div>
                  <div className="truncate text-[11px] text-slate-500">
                    {settings.polishEnabled
                      ? activeLlm?.descriptor.displayName ??
                        settings.activeLlmModelId
                      : "已关闭 · 识别原文直出"}
                  </div>
                </div>
              </div>
              <span
                className={`shrink-0 rounded-full px-2 py-0.5 text-[10px] font-medium ${llmBadge.cls}`}
              >
                {llmBadge.label}
              </span>
            </li>

            <li className="flex items-center justify-between gap-2 rounded-lg bg-slate-50/85 px-2.5 py-2">
              <div className="flex min-w-0 items-center gap-2">
                <Send className="h-3.5 w-3.5 shrink-0 text-slate-500" />
                <div className="min-w-0">
                  <div className="font-medium text-slate-800">4. 安全上屏</div>
                  <div className="truncate text-[11px] text-slate-500">
                    {settings.pasteMethod === "direct_type"
                      ? "逐字键入"
                      : "剪贴板粘贴并还原"}{" "}
                    · 窗口漂移自动拦截
                  </div>
                </div>
              </div>
              <span className="shrink-0 rounded-full bg-slate-100 px-2 py-0.5 text-[10px] font-medium text-slate-600 ring-1 ring-slate-200/70">
                防误写保护
              </span>
            </li>
          </ol>

          <div className="mt-3 flex items-center justify-between gap-2 border-t border-slate-100 pt-2.5">
            <span className="text-[10.5px] leading-snug text-slate-400">
              {forceLocalOnce
                ? "下一次听写将强制走本机模型，结束后自动恢复原路由"
                : hasOnline
                  ? "含在线步骤时，可单次临时降级本机且不改全局配置"
                  : "当前整条链路无需联网，音频与文本全程留在你的 Mac"}
            </span>
            {(hasOnline || forceLocalOnce) && (
              <button
                type="button"
                onClick={() => void handleToggleForceLocal()}
                className={`votype-press shrink-0 cursor-pointer rounded-lg px-2.5 py-1 text-[11px] font-semibold ${
                  forceLocalOnce
                    ? "border border-slate-200 bg-white text-slate-700 hover:bg-slate-50"
                    : "bg-emerald-600 text-white hover:bg-emerald-700"
                }`}
              >
                {forceLocalOnce ? "取消单次降级" : "下次仅用本机"}
              </button>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
