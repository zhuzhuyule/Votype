import { Badge, Box, Flex, Grid, Text, Tooltip } from "@radix-ui/themes";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { Card } from "../../../ui/Card";
import { DistributionSection } from "../shared/DistributionSection";
import { SummaryStatsGrid } from "../shared/SummaryStatsGrid";
import { useSummaryStore } from "../stores/summaryStore";
import {
  monthDates,
  monthLeadingBlanks,
  periodRange,
  todayIsoDate,
  weekDates,
  parseIsoDate,
} from "../summaryDate";
import { formatDurationMs, weekdayShort } from "../summaryFormat";
import type { DailyStats, SummaryStats, TaskCluster } from "../summaryTypes";

interface MonthViewProps {
  stats: SummaryStats | null;
}

/**
 * Month overview: monthly summary metrics, a Monday-first calendar activity
 * heatmap backed by `get_daily_stats` (single SQL query), and app/hour
 * distributions. Clicking any past/current day opens that day's DayView.
 */
export function MonthView({ stats }: MonthViewProps) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const { selectedDate, setSelectedDate, setViewMode } = useSummaryStore();

  const dates = useMemo(() => monthDates(selectedDate), [selectedDate]);
  const leadingBlanks = useMemo(
    () => monthLeadingBlanks(selectedDate),
    [selectedDate],
  );
  const today = todayIsoDate();

  // Monday..Sunday header labels using any Monday-first reference week
  const weekdayHeaders = useMemo(
    () =>
      weekDates("2026-11-09").map((d) => weekdayShort(parseIsoDate(d), locale)),
    [locale],
  );

  const [loading, setLoading] = useState(true);
  const [daily, setDaily] = useState<Record<string, DailyStats>>({});
  const [clusterCounts, setClusterCounts] = useState<Record<string, number>>(
    {},
  );

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    const { startTs, endTs } = periodRange(selectedDate, "month");
    (async () => {
      try {
        const [dailyRows, allClusters] = await Promise.all([
          invoke<DailyStats[]>("get_daily_stats", { startTs, endTs }).catch(
            () => [] as DailyStats[],
          ),
          invoke<TaskCluster[]>("get_task_clusters_by_date_range", {
            startDate: dates[0],
            endDate: dates[dates.length - 1],
          }).catch(() => [] as TaskCluster[]),
        ]);
        if (cancelled) return;
        setDaily(Object.fromEntries(dailyRows.map((r) => [r.date, r])));
        const counts: Record<string, number> = {};
        for (const c of allClusters) {
          counts[c.date] = (counts[c.date] ?? 0) + 1;
        }
        setClusterCounts(counts);
      } finally {
        if (!cancelled) setLoading(false);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [selectedDate, dates]);

  const totals = useMemo(() => {
    const rows = dates.map((d) => daily[d]).filter(Boolean) as DailyStats[];
    return {
      entries: rows.reduce((s, r) => s + r.entry_count, 0),
      durationMs: rows.reduce((s, r) => s + r.total_duration_ms, 0),
      chars: rows.reduce((s, r) => s + r.total_chars, 0),
      activeDays: rows.filter((r) => r.entry_count > 0).length,
    };
  }, [daily, dates]);

  const maxDayDuration = Math.max(
    1,
    ...dates.map((d) => daily[d]?.total_duration_ms ?? 0),
  );

  if (loading && totals.entries === 0) {
    return (
      <Card className="py-12 text-center">
        <Text size="2" color="gray">
          {t("common.loading")}
        </Text>
      </Card>
    );
  }

  if (totals.entries === 0) {
    return (
      <Card className="py-12 text-center">
        <Text size="3" color="gray">
          {t("settings.summary.monthView.empty")}
        </Text>
      </Card>
    );
  }

  return (
    <Flex direction="column" gap="4">
      {/* 1. Month totals */}
      <SummaryStatsGrid
        mode="month"
        entries={totals.entries}
        durationMs={totals.durationMs}
        chars={totals.chars}
        activeDays={totals.activeDays}
      />

      {/* 2. Calendar activity grid */}
      <Card>
        <Flex justify="between" align="baseline" mb="3">
          <Text size="2" weight="medium">
            {t("settings.summary.weekView.dailyActivity")}
          </Text>
          <Text size="1" color="gray">
            {t("settings.summary.monthView.clickDayHint")}
          </Text>
        </Flex>

        {/* Weekday headers */}
        <Grid columns="7" gap="2" mb="2">
          {weekdayHeaders.map((label, idx) => (
            <Text
              key={idx}
              size="1"
              color="gray"
              align="center"
              className="opacity-70"
            >
              {label}
            </Text>
          ))}
        </Grid>

        {/* Day cells */}
        <Grid columns="7" gap="2">
          {Array.from({ length: leadingBlanks }, (_, i) => (
            <Box key={`blank-${i}`} />
          ))}
          {dates.map((d) => {
            const row = daily[d];
            const tasks = clusterCounts[d] ?? 0;
            const isToday = d === today;
            const isFuture = d > today;
            const ratio = row ? row.total_duration_ms / maxDayDuration : 0;

            let bgClass = "bg-(--gray-a2)";
            if (row) {
              if (ratio > 0.66) bgClass = "bg-(--accent-a5)";
              else if (ratio > 0.33) bgClass = "bg-(--accent-a4)";
              else bgClass = "bg-(--accent-a3)";
            }

            const tooltipText = row
              ? `${d} · ${t("settings.summary.statsGrid.entryCount", {
                  count: row.entry_count,
                })} · ${formatDurationMs(row.total_duration_ms, t)} · ${t(
                  "settings.summary.statsGrid.charCount",
                  { count: row.total_chars },
                )}`
              : `${d} · ${t("settings.summary.weekView.noRecordings")}`;

            return (
              <Tooltip key={d} content={tooltipText}>
                <button
                  type="button"
                  disabled={isFuture}
                  onClick={() => {
                    setSelectedDate(d);
                    setViewMode("day");
                  }}
                  className={
                    "flex flex-col justify-between min-h-[72px] rounded-lg p-2 text-left transition-colors border " +
                    bgClass +
                    " " +
                    (isToday
                      ? "border-(--accent-9)"
                      : "border-transparent hover:border-(--gray-a6)") +
                    " " +
                    (isFuture
                      ? "opacity-35 cursor-default hover:border-transparent"
                      : "cursor-pointer")
                  }
                >
                  <Flex justify="between" align="center" className="w-full">
                    <Text
                      size="1"
                      weight={isToday ? "bold" : "medium"}
                      className={
                        isToday
                          ? "text-(--accent-11) tabular-nums"
                          : "tabular-nums"
                      }
                    >
                      {Number(d.slice(-2))}
                    </Text>
                    {tasks > 0 && (
                      <Badge size="1" variant="soft" color="blue">
                        {tasks}
                      </Badge>
                    )}
                  </Flex>

                  {row ? (
                    <Flex direction="column" gap="0" mt="1">
                      <Text
                        size="1"
                        weight="medium"
                        className="tabular-nums truncate"
                      >
                        {formatDurationMs(row.total_duration_ms, t)}
                      </Text>
                      <Text
                        size="1"
                        color="gray"
                        className="tabular-nums opacity-80"
                      >
                        {t("settings.summary.statsGrid.entryCount", {
                          count: row.entry_count,
                        })}
                      </Text>
                    </Flex>
                  ) : (
                    <Text size="1" color="gray" className="opacity-40">
                      —
                    </Text>
                  )}
                </button>
              </Tooltip>
            );
          })}
        </Grid>
      </Card>

      {/* 3. Distribution */}
      <DistributionSection stats={stats} />
    </Flex>
  );
}
