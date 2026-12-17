import { useMemo, useState } from "react";
import { BarChart3, Clock, Layers, X } from "lucide-react";
import type { DailyUsagePoint, UsageAnalytics } from "../../types";
import { SegmentedControl } from "../ui/Primitives";

export function formatSavedDuration(ms: number): string {
  if (ms < 60_000) {
    const secs = Math.max(0, Math.round(ms / 1000));
    return `${secs} 秒`;
  }
  const mins = Math.round(ms / 60_000);
  if (mins < 60) return `${mins} 分钟`;
  const hours = Math.floor(mins / 60);
  const rem = mins % 60;
  return rem > 0 ? `${hours} 小时 ${rem} 分` : `${hours} 小时`;
}

export type AnalyticsRangeDays = 7 | 30 | 0;

/**
 * Clean, gridline-free daily/weekly activity bar chart.
 * Supports 7d / 30d / All-Time (`0`) presets, hover callout, and clicking a bar to filter history.
 */
export function DailyActivityChart({
  analytics,
  rangeDays,
  selectedDate,
  onChangeRange,
  onSelectDate,
}: {
  analytics: UsageAnalytics | null;
  rangeDays: AnalyticsRangeDays;
  selectedDate: string | null;
  onChangeRange: (days: AnalyticsRangeDays) => void;
  onSelectDate: (date: string | null) => void;
}) {
  const [hovered, setHovered] = useState<DailyUsagePoint | null>(null);
  const daily = analytics?.daily ?? [];
  const maxEntries = Math.max(1, ...daily.map((d) => d.entries));
  const todayIso = useMemo(() => {
    const now = new Date();
    const pad = (n: number) => String(n).padStart(2, "0");
    return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
  }, []);
  const isWeeklyBucket = daily.some((d) => d.date.includes("~"));

  const formatTick = (label?: string, pickEnd = false): string => {
    if (!label) return "";
    if (!label.includes("~")) return label;
    const parts = label.split("~");
    return pickEnd ? parts[1] ?? label : parts[0] ?? label;
  };

  const activePoint =
    hovered ??
    (selectedDate ? daily.find((d) => d.date === selectedDate) ?? null : null);

  return (
    <section className="votype-card overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-slate-100/90 px-5 py-3.5">
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-2">
            <BarChart3 className="h-4 w-4 text-[#2563EB]" strokeWidth={1.9} />
            <h2 className="text-[14px] font-semibold tracking-[-0.01em] text-slate-900">
              听写活跃趋势
            </h2>
            {analytics && (
              <span className="tabular-nums text-[11.5px] text-slate-400">
                共 {analytics.totalEntries.toLocaleString()} 条 ·{" "}
                {analytics.totalChars.toLocaleString()} 字 · 约省{" "}
                {formatSavedDuration(analytics.estimatedTypingSavedMs)}
              </span>
            )}
          </div>
        </div>

        <div className="flex items-center gap-2">
          {selectedDate && (
            <button
              type="button"
              onClick={() => onSelectDate(null)}
              className="votype-press inline-flex h-7 items-center gap-1 rounded-md bg-blue-50 px-2 text-[11px] font-medium text-[#2563EB] hover:bg-blue-100/80"
            >
              <span>筛选：{selectedDate}</span>
              <X className="h-3 w-3" />
            </button>
          )}
          <SegmentedControl
            size="sm"
            ariaLabel="活跃趋势时间范围"
            value={String(rangeDays)}
            onChange={(v) => onChangeRange(Number(v) as AnalyticsRangeDays)}
            options={[
              { value: "7", label: "近 7 天" },
              { value: "30", label: "近 30 天" },
              { value: "0", label: "全部" },
            ]}
          />
        </div>
      </div>

      <div className="px-5 pt-4 pb-3.5">
        {/* Quiet dynamic readout strip */}
        <div className="mb-2.5 flex h-5 items-center justify-between text-[11.5px]">
          {activePoint ? (
            <div className="flex items-center gap-2 text-slate-700">
              <span className="tabular-nums font-semibold text-slate-900">
                {activePoint.date}
                {activePoint.date === todayIso ? "（今天）" : ""}
              </span>
              <span className="tabular-nums text-[#2563EB] font-medium">
                {activePoint.entries} 条听写
              </span>
              <span className="text-slate-300">·</span>
              <span className="tabular-nums text-slate-500">
                {activePoint.chars.toLocaleString()} 字
              </span>
            </div>
          ) : (
            <span className="text-slate-400">
              {isWeeklyBucket
                ? "当前按周聚合全部历史，悬停查看明细，点击柱条可筛选该周记录"
                : "悬停查看每日明细，点击任意柱条可筛选当日听写记录"}
            </span>
          )}
          <span className="tabular-nums text-[11px] text-slate-400">
            峰值 {maxEntries} 条/{isWeeklyBucket ? "周" : "天"} · 活跃 {analytics?.activeDays ?? 0} 天
          </span>
        </div>

        {/* Gridline-free rounded bar series */}
        <div
          className={`flex h-24 items-end ${daily.length > 35 ? "gap-[2px]" : daily.length > 14 ? "gap-[3.5px]" : "gap-2"}`}
          onMouseLeave={() => setHovered(null)}
        >
          {daily.map((pt) => {
            const pct = pt.entries > 0 ? Math.max(10, (pt.entries / maxEntries) * 100) : 4;
            const isSelected = selectedDate === pt.date;
            const isToday = pt.date === todayIso || pt.date.endsWith(`~${todayIso}`);
            const isPeak = pt.entries > 0 && pt.entries === maxEntries;

            const barColor =
              pt.entries === 0
                ? "bg-slate-200/75"
                : isSelected
                  ? "bg-[#1D4ED8] ring-2 ring-[#2563EB]/25"
                  : isPeak || isToday
                    ? "bg-[#2563EB]"
                    : "bg-[#2563EB]/65 hover:bg-[#2563EB]/90";

            return (
              <button
                key={pt.date}
                type="button"
                aria-label={`${pt.date}: ${pt.entries} 条`}
                onMouseEnter={() => setHovered(pt)}
                onFocus={() => setHovered(pt)}
                onClick={() => onSelectDate(isSelected ? null : pt.date)}
                className="group relative flex h-full flex-1 cursor-pointer items-end focus:outline-none"
              >
                <span
                  className={`w-full rounded-t-[4px] transition-all duration-150 ${barColor}`}
                  style={{ height: `${pct}%` }}
                />
              </button>
            );
          })}
        </div>

        {/* Minimal boundary date ticks */}
        <div className="mt-2 flex items-center justify-between text-[10.5px] tabular-nums text-slate-400">
          <span>{formatTick(daily[0]?.date, false)}</span>
          {daily.length > 4 && (
            <span>{formatTick(daily[Math.floor(daily.length / 2)]?.date, false)}</span>
          )}
          <span>{formatTick(daily[daily.length - 1]?.date, true)}</span>
        </div>
      </div>
    </section>
  );
}

/**
 * Balanced 2-column chart row: 24-hour activity histogram + Top Apps distribution bar list.
 */
export function HourlyAndAppsCharts({
  hourly,
  topApps,
}: {
  hourly: number[];
  topApps: { appName: string; entries: number; chars?: number }[];
}) {
  const [hoverHour, setHoverHour] = useState<number | null>(null);
  const maxHour = Math.max(1, ...hourly);
  const totalAppEntries = Math.max(
    1,
    topApps.reduce((s, a) => s + a.entries, 0)
  );
  const peakHour = hourly.reduce(
    (best, v, idx) => (v > (hourly[best] ?? 0) ? idx : best),
    0
  );

  return (
    <div className="grid grid-cols-1 gap-3.5 md:grid-cols-2">
      {/* 24-Hour Histogram */}
      <section className="votype-card flex flex-col justify-between p-4">
        <div className="mb-3 flex items-center justify-between gap-2">
          <div className="flex items-center gap-1.5">
            <Clock className="h-3.5 w-3.5 text-[#2563EB]" strokeWidth={1.9} />
            <h3 className="text-[13.5px] font-semibold text-slate-900">
              24 小时活跃时段
            </h3>
          </div>
          <span className="tabular-nums text-[11px] text-slate-400">
            {hoverHour !== null
              ? `${String(hoverHour).padStart(2, "0")}:00 · ${hourly[hoverHour] ?? 0} 条`
              : (hourly[peakHour] ?? 0) > 0
                ? `高峰 ${String(peakHour).padStart(2, "0")}:00`
                : "暂无数据"}
          </span>
        </div>

        <div
          className="flex h-24 items-end gap-[3px]"
          onMouseLeave={() => setHoverHour(null)}
        >
          {Array.from({ length: 24 }, (_, h) => {
            const count = hourly[h] ?? 0;
            const pct = count > 0 ? Math.max(10, (count / maxHour) * 100) : 4;
            const isPeak = count > 0 && count === maxHour;
            return (
              <div
                key={h}
                onMouseEnter={() => setHoverHour(h)}
                title={`${String(h).padStart(2, "0")}:00 · ${count} 条`}
                className="flex h-full flex-1 items-end"
              >
                <div
                  className={`w-full rounded-t-[3px] transition-all duration-150 ${
                    count === 0
                      ? "bg-slate-200/70"
                      : isPeak
                        ? "bg-[#2563EB]"
                        : "bg-[#2563EB]/60 hover:bg-[#2563EB]"
                  }`}
                  style={{ height: `${pct}%` }}
                />
              </div>
            );
          })}
        </div>

        <div className="mt-1.5 flex items-center justify-between text-[10px] tabular-nums text-slate-400">
          {["00", "06", "12", "18", "24"].map((t) => (
            <span key={t}>{t}</span>
          ))}
        </div>
      </section>

      {/* Top Applications Distribution */}
      <section className="votype-card flex flex-col justify-between p-4">
        <div className="mb-3 flex items-center justify-between gap-2">
          <div className="flex items-center gap-1.5">
            <Layers className="h-3.5 w-3.5 text-[#2563EB]" strokeWidth={1.9} />
            <h3 className="text-[13.5px] font-semibold text-slate-900">
              常用软件分布
            </h3>
          </div>
          <span className="tabular-nums text-[11px] text-slate-400">
            Top {Math.min(6, topApps.length)}
          </span>
        </div>

        {topApps.length === 0 ? (
          <div className="flex flex-1 items-center justify-center py-6 text-xs text-slate-400">
            当前周期暂无应用使用记录
          </div>
        ) : (
          <div className="space-y-2.5">
            {topApps.slice(0, 6).map((item) => {
              const pct = Math.round((item.entries / totalAppEntries) * 100);
              return (
                <div key={item.appName} className="flex items-center gap-2.5 text-xs">
                  <span className="w-24 shrink-0 truncate font-medium text-slate-700">
                    {item.appName}
                  </span>
                  <div className="h-1.5 flex-1 overflow-hidden rounded-full bg-slate-100">
                    <div
                      className="h-full rounded-full bg-[#2563EB]/80 transition-all duration-300"
                      style={{ width: `${Math.max(4, pct)}%` }}
                    />
                  </div>
                  <span className="w-20 shrink-0 text-right tabular-nums text-[11px] text-slate-500">
                    {pct}% · {item.entries} 条
                  </span>
                </div>
              );
            })}
          </div>
        )}
      </section>
    </div>
  );
}

/**
 * Monday-first monthly calendar activity heatmap (click any day cell to jump to Day summary).
 */
export function MonthlyActivityHeatmap({
  monthKey,
  daily,
  onJumpDay,
}: {
  monthKey: string; // YYYY-MM
  daily: DailyUsagePoint[];
  onJumpDay: (isoDate: string) => void;
}) {
  const [year, month] = monthKey.split("-").map(Number);
  const safeYear = Number.isFinite(year) ? year : new Date().getFullYear();
  const safeMonth = Number.isFinite(month) ? month : new Date().getMonth() + 1;
  const daysInMonth = new Date(safeYear, safeMonth, 0).getDate();
  const firstWeekday = (new Date(safeYear, safeMonth - 1, 1).getDay() + 6) % 7; // Mon=0..Sun=6
  const todayIso = new Date().toISOString().slice(0, 10);

  const byDate = useMemo(
    () => Object.fromEntries(daily.map((d) => [d.date, d])),
    [daily]
  );

  const monthPoints = Array.from({ length: daysInMonth }, (_, i) => {
    const day = String(i + 1).padStart(2, "0");
    const iso = `${safeYear}-${String(safeMonth).padStart(2, "0")}-${day}`;
    return { iso, dayNum: i + 1, data: byDate[iso] ?? null };
  });
  const maxEntries = Math.max(1, ...monthPoints.map((p) => p.data?.entries ?? 0));

  return (
    <section className="votype-card p-4">
      <div className="mb-3 flex items-center justify-between">
        <h3 className="text-[13.5px] font-semibold text-slate-900">
          月度听写日历热力图（{safeYear} 年 {safeMonth} 月）
        </h3>
        <span className="text-[11px] text-slate-400">点击任意日期切换至当日总结</span>
      </div>

      <div className="mb-1.5 grid grid-cols-7 gap-1.5 text-center text-[10.5px] font-medium text-slate-400">
        {["一", "二", "三", "四", "五", "六", "日"].map((w) => (
          <div key={w}>{w}</div>
        ))}
      </div>

      <div className="grid grid-cols-7 gap-1.5">
        {Array.from({ length: firstWeekday }, (_, i) => (
          <div key={`blank-${i}`} />
        ))}
        {monthPoints.map(({ iso, dayNum, data }) => {
          const count = data?.entries ?? 0;
          const ratio = count / maxEntries;
          const isToday = iso === todayIso;
          const isFuture = iso > todayIso;

          let tone = "bg-slate-100/75 text-slate-500";
          if (count > 0) {
            if (ratio > 0.66) tone = "bg-[#2563EB]/25 text-[#1D4ED8]";
            else if (ratio > 0.33) tone = "bg-[#2563EB]/15 text-[#1D4ED8]";
            else tone = "bg-[#2563EB]/8 text-slate-800";
          }

          return (
            <button
              key={iso}
              type="button"
              disabled={isFuture}
              onClick={() => onJumpDay(iso)}
              title={
                count > 0
                  ? `${iso} · ${count} 条 · ${(data?.chars ?? 0).toLocaleString()} 字`
                  : `${iso} · 无记录`
              }
              className={`votype-press flex min-h-[54px] flex-col justify-between rounded-lg border p-1.5 text-left transition-colors ${tone} ${
                isToday
                  ? "border-[#2563EB]"
                  : "border-transparent hover:border-slate-300"
              } ${isFuture ? "cursor-default opacity-35 hover:border-transparent" : "cursor-pointer"}`}
            >
              <span className="tabular-nums text-[11px] font-semibold">{dayNum}</span>
              {count > 0 && (
                <span className="tabular-nums truncate text-[10px] opacity-85">
                  {count} 条
                </span>
              )}
            </button>
          );
        })}
      </div>
    </section>
  );
}
