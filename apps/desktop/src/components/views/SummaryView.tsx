import { useCallback, useEffect, useState } from "react";
import {
  BarChart3,
  CalendarDays,
  Check,
  Clock,
  Copy,
  FileText,
  GitMerge,
  Layers,
  Loader2,
  RefreshCw,
  Sparkles,
  Trash2,
} from "lucide-react";
import { desktopApi } from "../../api";
import type { SummarySnapshot, UsageAnalytics } from "../../types";
import {
  formatSavedDuration,
  HourlyAndAppsCharts,
  MonthlyActivityHeatmap,
} from "../charts/AnalyticsCharts";
import { MarkdownContent } from "../ui/MarkdownContent";
import {
  ActionButton,
  CalloutBanner,
  EmptyState,
  PageHeader,
  SegmentedControl,
  SettingsGroup,
} from "../ui/Primitives";

export function SummaryView() {
  const [periodKind, setPeriodKind] = useState<"day" | "week" | "month">("day");
  const [periodKey, setPeriodKey] = useState<string>(() =>
    new Date().toISOString().slice(0, 10)
  );
  const [snapshot, setSnapshot] = useState<SummarySnapshot | null>(null);
  const [analytics, setAnalytics] = useState<UsageAnalytics | null>(null);
  const [loading, setLoading] = useState(false);
  const [generating, setGenerating] = useState(false);
  const [mergeSourceId, setMergeSourceId] = useState<number | null>(null);
  const [copiedReport, setCopiedReport] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadSnapshot = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const keyArg =
        periodKind === "month" ? periodKey.slice(0, 7) : periodKey;
      const chartSpan = periodKind === "month" ? 60 : periodKind === "week" ? 14 : 7;
      const [snap, stats] = await Promise.all([
        desktopApi.getSummarySnapshot(periodKind, keyArg),
        desktopApi.getUsageAnalytics(chartSpan),
      ]);
      setSnapshot(snap);
      setAnalytics(stats);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, [periodKind, periodKey]);

  useEffect(() => {
    void loadSnapshot();
  }, [loadSnapshot]);

  const handleGenerate = async () => {
    setGenerating(true);
    setError(null);
    try {
      const keyArg =
        periodKind === "month" ? periodKey.slice(0, 7) : periodKey;
      const snap = await desktopApi.generateSummary(periodKind, keyArg);
      setSnapshot(snap);
    } catch (e) {
      setError(String(e));
    } finally {
      setGenerating(false);
    }
  };

  const handleDeleteCluster = async (id: number) => {
    await desktopApi.deleteTaskCluster(id);
    if (mergeSourceId === id) setMergeSourceId(null);
    await loadSnapshot();
  };

  const handleMergeClick = async (clusterId: number) => {
    if (mergeSourceId === null) {
      setMergeSourceId(clusterId);
      return;
    }
    if (mergeSourceId === clusterId) {
      setMergeSourceId(null);
      return;
    }
    await desktopApi.mergeTaskClusters(mergeSourceId, clusterId);
    setMergeSourceId(null);
    await loadSnapshot();
  };

  const periodSavedMs = Math.round(((snapshot?.totalChars ?? 0) * 60_000) / 45);
  const mergedTopApps =
    snapshot && snapshot.appDistribution.length > 0
      ? snapshot.appDistribution.map(([appName, entries]) => ({ appName, entries }))
      : analytics?.topApps ?? [];

  return (
    <div className="space-y-5">
      <PageHeader
        title="AI 工作总结与任务聚类"
        description="按日 / 周 / 月自动聚类语音听写记录，提炼工作复盘摘要并支持手动合并与清理聚类卡片。"
        actions={
          <>
            <SegmentedControl
              ariaLabel="总结周期"
              value={periodKind}
              onChange={setPeriodKind}
              options={[
                { value: "day", label: "按日" },
                { value: "week", label: "按周" },
                { value: "month", label: "按月" },
              ]}
            />

            <input
              type={periodKind === "month" ? "month" : "date"}
              value={periodKind === "month" ? periodKey.slice(0, 7) : periodKey}
              onChange={(e) => setPeriodKey(e.target.value)}
              className="votype-input px-2.5"
            />

            <ActionButton
              variant="primary"
              disabled={generating}
              onClick={() => void handleGenerate()}
              className="px-3.5"
            >
              {generating ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Sparkles className="h-3.5 w-3.5" strokeWidth={2} />
              )}
              {generating ? "生成中…" : "生成 AI 总结"}
            </ActionButton>
          </>
        }
      />

      {/* Period Metric Ribbon (4 equal-height tiles incl. typing equivalent time) */}
      <div className="votype-card grid grid-cols-2 divide-y divide-slate-100 overflow-hidden sm:grid-cols-4 sm:divide-x sm:divide-y-0">
        <div className="px-4 py-3.5">
          <div className="flex items-center gap-1.5 text-[11.5px] font-medium text-slate-500">
            <CalendarDays className="h-3.5 w-3.5 text-[#2563EB]" strokeWidth={1.85} />
            当前周期
          </div>
          <div className="mt-1 text-[16px] font-semibold tabular-nums tracking-[-0.015em] text-slate-900">
            {snapshot?.periodKey ?? periodKey}
          </div>
        </div>
        <div className="px-4 py-3.5">
          <div className="flex items-center gap-1.5 text-[11.5px] font-medium text-slate-500">
            <BarChart3 className="h-3.5 w-3.5 text-slate-400" strokeWidth={1.85} />
            听写条数
          </div>
          <div className="mt-1 text-[20px] font-semibold tabular-nums tracking-[-0.02em] text-slate-900">
            {snapshot?.totalEntries ?? 0}
          </div>
        </div>
        <div className="px-4 py-3.5">
          <div className="flex items-center gap-1.5 text-[11.5px] font-medium text-slate-500">
            <FileText className="h-3.5 w-3.5 text-slate-400" strokeWidth={1.85} />
            累计产出字数
          </div>
          <div className="mt-1 text-[20px] font-semibold tabular-nums tracking-[-0.02em] text-slate-900">
            {(snapshot?.totalChars ?? 0).toLocaleString()}
          </div>
        </div>
        <div className="px-4 py-3.5">
          <div className="flex items-center gap-1.5 text-[11.5px] font-medium text-slate-500">
            <Clock className="h-3.5 w-3.5 text-emerald-600" strokeWidth={1.85} />
            等效打字耗时
          </div>
          <div className="mt-1 text-[18px] font-semibold tabular-nums tracking-[-0.02em] text-slate-900">
            {formatSavedDuration(periodSavedMs)}
          </div>
        </div>
      </div>

      {/* Monthly Calendar Heatmap (shown in month mode) */}
      {periodKind === "month" && analytics && (
        <MonthlyActivityHeatmap
          monthKey={periodKey.slice(0, 7)}
          daily={analytics.daily}
          onJumpDay={(iso) => {
            setPeriodKey(iso);
            setPeriodKind("day");
          }}
        />
      )}

      {error && <CalloutBanner tone="danger" title="总结加载失败" description={error} />}

      {/* Executive Summary Report */}
      <SettingsGroup
        title={snapshot?.report?.headline || "周期复盘摘要"}
        description={
          snapshot?.report
            ? `由 ${snapshot.report.modelUsed} 生成 · 共覆盖 ${snapshot.report.totalEntries} 条听写`
            : "点击右上角「生成 AI 总结」即可基于当前周期听写记录生成结构化复盘"
        }
        actions={
          <div className="flex items-center gap-1.5">
            {snapshot?.report?.markdownBody && (
              <ActionButton
                size="sm"
                onClick={() => {
                  void navigator.clipboard.writeText(
                    snapshot.report?.markdownBody ?? ""
                  );
                  setCopiedReport(true);
                  window.setTimeout(() => setCopiedReport(false), 1600);
                }}
              >
                {copiedReport ? (
                  <Check className="h-3 w-3 text-emerald-600" strokeWidth={2.2} />
                ) : (
                  <Copy className="h-3 w-3" strokeWidth={2} />
                )}
                {copiedReport ? "已复制" : "复制"}
              </ActionButton>
            )}
            <ActionButton size="sm" onClick={() => void loadSnapshot()}>
              <RefreshCw
                className={`h-3 w-3 ${loading ? "animate-spin" : ""}`}
                strokeWidth={2}
              />
              刷新
            </ActionButton>
          </div>
        }
      >
        <div className="px-5 py-4">
          {snapshot?.report ? (
            <MarkdownContent content={snapshot.report.markdownBody} />
          ) : (
            <EmptyState
              icon={Sparkles}
              title="暂未生成该周期总结"
              description="点击右上角「生成 AI 总结」，自动汇总当日/本周/本月听写内容与关键事项。"
            />
          )}
        </div>
      </SettingsGroup>

      {/* 24-Hour Activity & Top Applications Dual Charts */}
      <HourlyAndAppsCharts
        hourly={analytics?.hourly ?? []}
        topApps={mergedTopApps}
      />

      {/* Task Clusters */}
      <SettingsGroup
        title={`任务聚类（${snapshot?.clusters.length ?? 0}）`}
        description={
          mergeSourceId !== null
            ? "请选择另一个聚类卡片作为合并目标（再点一次原卡片取消合并）"
            : "按应用与主题自动归类；可点击「合并」将两个主题合并，或删除冗余聚类"
        }
      >
        {snapshot && snapshot.clusters.length > 0 ? (
          snapshot.clusters.map((cluster) => {
            const isMergeSource = mergeSourceId === cluster.id;
            return (
              <div
                key={cluster.id}
                className={`flex flex-wrap items-start justify-between gap-4 px-5 py-3.5 transition-colors ${
                  isMergeSource ? "bg-blue-50/55" : "hover:bg-slate-50/70"
                }`}
              >
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="text-[13.5px] font-semibold text-slate-900">
                      {cluster.title}
                    </span>
                    <span className="rounded-md bg-slate-100 px-1.5 py-0.5 text-[11px] tabular-nums text-slate-500">
                      {cluster.totalChars} 字
                    </span>
                  </div>
                  <p className="mt-1 line-clamp-2 text-[12px] leading-relaxed text-slate-600">
                    {cluster.summary}
                  </p>
                </div>
                <div className="flex shrink-0 items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => void handleMergeClick(cluster.id)}
                    className={`votype-press inline-flex h-7 items-center gap-1 rounded-lg border px-2.5 text-[11.5px] font-medium transition-colors ${
                      isMergeSource
                        ? "border-[#2563EB] bg-[#2563EB] text-white"
                        : mergeSourceId !== null
                          ? "border-blue-300 bg-blue-50 text-[#2563EB]"
                          : "border-slate-200/90 bg-white text-slate-600 hover:bg-slate-50"
                    }`}
                  >
                    <GitMerge className="h-3 w-3" strokeWidth={2} />
                    {isMergeSource
                      ? "取消合并"
                      : mergeSourceId !== null
                        ? "合并到此"
                        : "合并"}
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleDeleteCluster(cluster.id)}
                    className="votype-press inline-flex h-7 w-7 items-center justify-center rounded-lg border border-slate-200/90 bg-white text-slate-400 hover:border-rose-200 hover:bg-rose-50 hover:text-rose-600"
                    title="删除聚类"
                  >
                    <Trash2 className="h-3.5 w-3.5" strokeWidth={1.85} />
                  </button>
                </div>
              </div>
            );
          })
        ) : (
          <EmptyState
            icon={Layers}
            title="暂无任务聚类"
            description="生成总结后自动按应用和主题归类，支持合并相近任务。"
          />
        )}
      </SettingsGroup>
    </div>
  );
}
