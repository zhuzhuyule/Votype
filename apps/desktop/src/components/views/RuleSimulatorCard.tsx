import { useMemo, useState } from "react";
import { ChevronDown, ChevronUp, FlaskConical, ShieldCheck } from "lucide-react";
import type { AppSettings, PerAppRule, TitleRule } from "../../types";
import { SelectField } from "../ui/Primitives";

const SAMPLE_UTTERANCE = "嗯那个帮我把下午三点的接口评审同步一下";

function matchesTitleRule(rule: TitleRule, title: string): boolean {
  const pat = rule.pattern.trim();
  if (!pat || !title.trim()) return false;
  const tLower = title.toLowerCase();
  const pLower = pat.toLowerCase();
  if (rule.matchType === "exact") return tLower === pLower;
  if (rule.matchType === "prefix") return tLower.startsWith(pLower);
  if (rule.matchType === "regex") {
    try {
      return new RegExp(pat, "i").test(title);
    } catch {
      return false;
    }
  }
  return tLower.includes(pLower);
}

function policyLabel(policy: string): string {
  if (policy === "always") return "弹出二次改写窗";
  if (policy === "never") return "直接上屏";
  return "按默认策略";
}

/**
 * Interactive "同一句话，在不同窗口里" rule simulator + 3-layer precedence proof sheet
 * (1. 指定窗口标题子规则 -> 2. 分应用规则 -> 3. 全局通用默认).
 */
export function RuleSimulatorCard({
  settings,
  installedApps,
}: {
  settings: AppSettings;
  installedApps: string[];
}) {
  const appOptions = useMemo(() => {
    const set = new Set<string>();
    for (const r of settings.perAppRules) {
      for (const a of r.apps) {
        if (a.trim()) set.add(a.trim());
      }
    }
    for (const a of installedApps.slice(0, 12)) {
      if (a.trim()) set.add(a.trim());
    }
    if (set.size === 0) {
      ["Cursor", "WeChat", "Slack", "Mail"].forEach((x) => set.add(x));
    }
    return [...set];
  }, [installedApps, settings.perAppRules]);

  const [selectedApp, setSelectedApp] = useState<string>(() => appOptions[0] ?? "Cursor");
  const [windowTitle, setWindowTitle] = useState("");
  const [simulateUnreadableTitle, setSimulateUnreadableTitle] = useState(false);
  const [showProof, setShowProof] = useState(false);

  const effectiveApp = appOptions.includes(selectedApp)
    ? selectedApp
    : appOptions[0] ?? "Cursor";

  const evaluation = useMemo(() => {
    const appLower = effectiveApp.toLowerCase();
    const matchedAppRule: PerAppRule | undefined = settings.perAppRules.find((r) =>
      r.apps.some((a) => a.trim().toLowerCase() === appLower)
    );
    const effectiveTitle = simulateUnreadableTitle ? "" : windowTitle.trim();
    const matchedTitleRule: TitleRule | undefined =
      matchedAppRule && effectiveTitle
        ? (matchedAppRule.titleRules ?? []).find((tr) =>
            matchesTitleRule(tr, effectiveTitle)
          )
        : undefined;

    const winningLayer: 1 | 2 | 3 = matchedTitleRule
      ? 1
      : matchedAppRule
        ? 2
        : 3;

    const effectivePolicy =
      matchedTitleRule?.reviewPolicy ??
      matchedAppRule?.reviewPolicy ??
      "never";
    const translateEn = Boolean(matchedAppRule?.translateToEnglish);
    const quickLang = settings.quickTranslateTargetLang ?? "off";

    const previewOutput = !settings.polishEnabled
      ? SAMPLE_UTTERANCE
      : translateEn || quickLang === "en"
        ? "Please sync the 3:00 PM API review notes."
        : "帮我把下午 3 点的接口评审同步一下。";

    const layers = [
      {
        level: 1,
        title: "第 1 层 · 指定窗口标题子规则",
        status: matchedTitleRule
          ? ("adopted" as const)
          : simulateUnreadableTitle
            ? ("skipped_unreadable" as const)
            : ("skipped" as const),
        detail: matchedTitleRule
          ? `命中关键词「${matchedTitleRule.pattern}」→ ${policyLabel(matchedTitleRule.reviewPolicy)}`
          : simulateUnreadableTitle
            ? "已模拟无法读取当前窗口标题，自动安全降级到第 2 层"
            : matchedAppRule && (matchedAppRule.titleRules?.length ?? 0) > 0
              ? `当前标题未命中「${matchedAppRule.name}」下的 ${matchedAppRule.titleRules!.length} 条标题子规则`
              : "未配置适用的窗口标题子规则",
      },
      {
        level: 2,
        title: "第 2 层 · 分应用专属规则",
        status: matchedAppRule
          ? winningLayer === 2
            ? ("adopted" as const)
            : ("overridden" as const)
          : ("skipped" as const),
        detail: matchedAppRule
          ? `命中规则「${matchedAppRule.name}」（${policyLabel(matchedAppRule.reviewPolicy)}${
              matchedAppRule.translateToEnglish ? " · 自动中译英" : ""
            }${
              matchedAppRule.disableSelectionClipboardFallback
                ? " · 禁用剪贴板兜底"
                : ""
            }）`
          : `未找到包含「${effectiveApp}」的分应用规则`,
      },
      {
        level: 3,
        title: "第 3 层 · 全局通用默认",
        status: winningLayer === 3 ? ("adopted" as const) : ("standby" as const),
        detail: settings.polishEnabled
          ? `智能润色已开启 · 默认直接上屏${
              quickLang !== "off" ? ` · 快捷翻译(${quickLang})` : ""
            }`
          : "润色已关闭 · 识别原文直出",
      },
    ];

    return {
      winningLayer,
      effectivePolicy,
      translateEn,
      previewOutput,
      layers,
    };
  }, [
    effectiveApp,
    settings.perAppRules,
    settings.polishEnabled,
    settings.quickTranslateTargetLang,
    simulateUnreadableTitle,
    windowTitle,
  ]);

  return (
    <section className="votype-card overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-slate-100/90 px-4 py-2.5">
        <div className="flex items-center gap-2">
          <FlaskConical
            className="h-4 w-4 text-[var(--accent)]"
            strokeWidth={1.9}
          />
          <h2 className="text-[13px] font-semibold text-slate-900">
            规则实时试演台 · 同一句话在不同窗口里的效果
          </h2>
        </div>
        <button
          type="button"
          onClick={() => setShowProof((v) => !v)}
          aria-expanded={showProof}
          className="votype-press inline-flex h-6 cursor-pointer items-center gap-1 rounded-md border border-slate-200/90 bg-white px-2 text-[11px] font-medium text-slate-600 hover:border-slate-300 hover:text-slate-900"
        >
          <ShieldCheck className="h-3 w-3 text-[var(--accent)]" />
          <span>为什么这样写？</span>
          {showProof ? (
            <ChevronUp className="h-3 w-3" />
          ) : (
            <ChevronDown className="h-3 w-3" />
          )}
        </button>
      </div>

      <div className="space-y-3 p-4">
        <div className="flex flex-wrap items-center gap-2.5">
          <SelectField
            compact
            aria-label="试演目标应用"
            value={effectiveApp}
            onChange={(e) => setSelectedApp(e.target.value)}
            className="w-[155px]"
          >
            {appOptions.map((app) => (
              <option key={app} value={app}>
                {app}
              </option>
            ))}
          </SelectField>

          <input
            type="text"
            aria-label="模拟窗口标题"
            disabled={simulateUnreadableTitle}
            value={windowTitle}
            onChange={(e) => setWindowTitle(e.target.value)}
            placeholder="输入模拟窗口标题（如 PR #12 / AI-Mail）"
            className="h-7 min-w-[200px] flex-1 rounded-lg border border-slate-200/90 bg-white px-2.5 text-xs text-slate-800 disabled:bg-slate-100 disabled:text-slate-400"
          />

          <label className="inline-flex cursor-pointer items-center gap-1.5 text-[11.5px] text-slate-600">
            <input
              type="checkbox"
              checked={simulateUnreadableTitle}
              onChange={(e) => setSimulateUnreadableTitle(e.target.checked)}
              className="rounded border-slate-300"
            />
            模拟无法读取标题
          </label>
        </div>

        {/* Before / After Live Comparison */}
        <div className="grid grid-cols-1 gap-2.5 md:grid-cols-2">
          <div className="rounded-xl bg-slate-50/90 px-3.5 py-2.5 ring-1 ring-slate-200/70">
            <div className="text-[10.5px] font-medium text-slate-400">
              口述原话样例
            </div>
            <p className="mt-1 text-[12.5px] text-slate-600">
              {SAMPLE_UTTERANCE}
            </p>
          </div>
          <div className="rounded-xl bg-[var(--accent-soft)]/70 px-3.5 py-2.5 ring-1 ring-[var(--accent-border)]">
            <div className="flex flex-wrap items-center justify-between gap-1.5 text-[10.5px]">
              <span className="font-semibold text-[var(--accent)]">
                命中第 {evaluation.winningLayer} 层 · 最终效果
              </span>
              <span className="rounded-full bg-white/90 px-2 py-0.5 font-medium text-slate-700 ring-1 ring-slate-200/70">
                {policyLabel(evaluation.effectivePolicy)}
                {evaluation.translateEn ? " · 自动译英" : ""}
              </span>
            </div>
            <p className="mt-1 text-[13px] font-medium text-slate-900">
              {evaluation.previewOutput}
            </p>
          </div>
        </div>

        {/* 3-Layer Precedence Proof Sheet */}
        {showProof && (
          <div
            aria-label="三层规则优先级证明单"
            className="space-y-1.5 rounded-xl border border-slate-200/80 bg-slate-50/60 p-3 text-xs"
          >
            <div className="text-[11px] font-medium text-slate-500">
              三层优先级证明单（每次只命中最高一层，绝不暗中叠加越权）：
            </div>
            {evaluation.layers.map((layer) => {
              const badge =
                layer.status === "adopted"
                  ? {
                      text: "采用",
                      cls: "bg-emerald-50 text-emerald-700 ring-1 ring-emerald-200/80",
                    }
                  : layer.status === "overridden"
                    ? {
                        text: "已被上层覆盖",
                        cls: "bg-blue-50 text-blue-700 ring-1 ring-blue-200/70",
                      }
                    : layer.status === "standby"
                      ? {
                          text: "备用",
                          cls: "bg-slate-100 text-slate-500 ring-1 ring-slate-200/70",
                        }
                      : {
                          text: "跳过",
                          cls: "bg-slate-100 text-slate-400 ring-1 ring-slate-200/60",
                        };
              return (
                <div
                  key={layer.level}
                  className={`flex flex-wrap items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 ${
                    layer.status === "adopted"
                      ? "bg-white ring-1 ring-emerald-200/80"
                      : "bg-white/60"
                  }`}
                >
                  <div className="min-w-0">
                    <span className="font-semibold text-slate-800">
                      {layer.title}
                    </span>
                    <span className="ml-2 text-[11.5px] text-slate-500">
                      {layer.detail}
                    </span>
                  </div>
                  <span
                    className={`shrink-0 rounded-full px-2 py-0.5 text-[10.5px] font-medium ${badge.cls}`}
                  >
                    {badge.text}
                  </span>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </section>
  );
}
