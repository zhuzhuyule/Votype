import {
  Badge,
  Box,
  Button,
  Flex,
  Grid,
  Text,
  Tooltip,
} from "@radix-ui/themes";
import { IconSparkles } from "@tabler/icons-react";
import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { AppIcon } from "../../../shared/AppIcon";
import { Card } from "../../../ui/Card";
import { STATUS_COLORS, statusLabelKey } from "../cluster/clusterStatus";
import { DistributionSection } from "../shared/DistributionSection";
import { SummaryStatsGrid } from "../shared/SummaryStatsGrid";
import { useSummaryStore } from "../stores/summaryStore";
import {
  parseIsoDate,
  periodRange,
  todayIsoDate,
  weekDates,
} from "../summaryDate";
import { formatDurationMs, weekdayShort } from "../summaryFormat";
import type { DailyStats, SummaryStats, TaskCluster } from "../summaryTypes";

interface WeekViewProps {
  /** Week-level aggregates (apps / hours) from the summary stats query. */
  stats: SummaryStats | null;
}

/**
 * Week overview, built from recording statistics so it is useful without
 * any AI processing. AI task clusters are shown as a supplement and are only
 * generated on explicit request ("整理任务"), never automatically.
 */
export function WeekView({ stats }: WeekViewProps) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const { selectedDate, setSelectedDate, setViewMode } = useSummaryStore();

  const dates = useMemo(() => weekDates(selectedDate), [selectedDate]);
  const today = todayIsoDate();

  const [loading, setLoading] = useState(true);
  const [daily, setDaily] = useState<Record<string, DailyStats>>({});
  const [clustersByDate, setClustersByDate] = useState<
    Record<string, TaskCluster[]>
  >({});
  const [organizing, setOrganizing] = useState<Set<string>>(new Set());

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    const { startTs, endTs } = periodRange(selectedDate, "week");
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
        const grouped: Record<string, TaskCluster[]> = {};
        for (const c of allClusters) {
          (grouped[c.date] ??= []).push(c);
        }
        setClustersByDate(grouped);
      } finally {
        if (!cancelled) setLoading(false);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [selectedDate, dates]);

  const openDay = (d: string) => {
    setSelectedDate(d);
    setViewMode("day");
  };

  const organizeDay = useCallback(
    async (date: string) => {
      setOrganizing((s) => new Set(s).add(date));
      try {
        const list = await invoke<TaskCluster[]>("generate_task_clusters", {
          date,
          force: false,
        });
        setClustersByDate((prev) => ({ ...prev, [date]: list }));
      } catch (e) {
        toast.error(t("settings.summary.aiCallFailed", { error: String(e) }));
      } finally {
        setOrganizing((s) => {
          const next = new Set(s);
          next.delete(date);
          return next;
        });
      }
    },
    [t],
  );

  // ---- Derived data -------------------------------------------------------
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

  const keywords = useMemo(() => {
    const counts = new Map<string, number>();
    for (const list of Object.values(clustersByDate)) {
      for (const c of list) {
        for (const k of c.keywords) counts.set(k, (counts.get(k) ?? 0) + 1);
      }
    }
    return Array.from(counts.entries())
      .sort((a, b) => b[1] - a[1])
      .slice(0, 10);
  }, [clustersByDate]);

  const daysWithEntries = dates.filter((d) => (daily[d]?.entry_count ?? 0) > 0);
  const taskCount = daysWithEntries.reduce(
    (s, d) => s + (clustersByDate[d]?.length ?? 0),
    0,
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
          {t("settings.summary.weekView.empty")}
        </Text>
      </Card>
    );
  }

  return (
    <Flex direction="column" gap="4">
      {/* 1. Week totals */}
      <SummaryStatsGrid
        mode="week"
        entries={totals.entries}
        durationMs={totals.durationMs}
        chars={totals.chars}
        activeDays={totals.activeDays}
      />

      {/* 2. Daily activity */}
      <Card>
        <Flex justify="between" align="baseline" mb="3">
          <Text size="2" weight="medium">
            {t("settings.summary.weekView.dailyActivity")}
          </Text>
          <Text size="1" color="gray">
            {t("settings.summary.weekView.byDuration")}
          </Text>
        </Flex>
        <Grid columns="7" gap="2">
          {dates.map((d) => {
            const row = daily[d];
            const pct = row
              ? (row.total_duration_ms / maxDayDuration) * 100
              : 0;
            const isToday = d === today;
            const isFuture = d > today;
            return (
              <Tooltip
                key={d}
                content={
                  row
                    ? `${t("settings.summary.statsGrid.entryCount", {
                        count: row.entry_count,
                      })} · ${formatDurationMs(row.total_duration_ms, t)} · ${t(
                        "settings.summary.statsGrid.charCount",
                        { count: row.total_chars },
                      )}`
                    : t("settings.summary.weekView.noRecordings")
                }
              >
                <button
                  type="button"
                  onClick={() => openDay(d)}
                  disabled={isFuture}
                  className="group flex flex-col items-center gap-1.5 rounded-lg py-1 transition-colors hover:bg-(--gray-a3) disabled:cursor-default disabled:hover:bg-transparent cursor-pointer"
                >
                  <Text size="1" color="gray" className="tabular-nums h-4">
                    {row ? formatDurationMs(row.total_duration_ms, t) : ""}
                  </Text>
                  <Box className="relative h-28 w-full max-w-10 flex items-end">
                    <Box
                      className={
                        "w-full rounded-md transition-all " +
                        (row
                          ? isToday
                            ? "bg-(--accent-9)"
                            : "bg-(--accent-a7) group-hover:bg-(--accent-9)"
                          : "bg-(--gray-a3)")
                      }
                      style={{ height: row ? `${Math.max(pct, 6)}%` : "4px" }}
                    />
                  </Box>
                  <Text
                    size="1"
                    weight={isToday ? "bold" : "regular"}
                    color={isToday ? undefined : "gray"}
                    className={isToday ? "text-(--accent-11)" : ""}
                  >
                    {weekdayShort(parseIsoDate(d), locale)}
                  </Text>
                  <Text
                    size="1"
                    color="gray"
                    className="tabular-nums opacity-70"
                  >
                    {d.slice(5).replace("-", "/")}
                  </Text>
                </button>
              </Tooltip>
            );
          })}
        </Grid>
      </Card>

      {/* 3. Distribution */}
      <DistributionSection stats={stats} />

      {/* 4. Tasks of the week (AI clusters, generated on demand) */}
      <Card>
        <Flex justify="between" align="center" mb="3" gap="3" wrap="wrap">
          <Text size="2" weight="medium">
            {t("settings.summary.weekView.tasks")}
            {taskCount > 0 && (
              <Text size="1" color="gray" className="ml-2">
                {taskCount}
              </Text>
            )}
          </Text>
          {keywords.length > 0 && (
            <Flex gap="1" wrap="wrap" justify="end">
              {keywords.map(([k, n]) => (
                <Badge
                  key={k}
                  size="1"
                  variant="soft"
                  color={n >= 3 ? "blue" : "gray"}
                >
                  {k}
                </Badge>
              ))}
            </Flex>
          )}
        </Flex>

        <Flex direction="column" gap="3">
          {daysWithEntries.map((d) => {
            const clusters = clustersByDate[d] ?? [];
            const row = daily[d];
            return (
              <Box key={d}>
                <Flex align="center" justify="between" mb="1">
                  <button
                    type="button"
                    onClick={() => openDay(d)}
                    className="text-left hover:underline cursor-pointer"
                  >
                    <Text size="1" weight="medium">
                      {weekdayShort(parseIsoDate(d), locale)}{" "}
                      {d.slice(5).replace("-", "/")}
                    </Text>
                    <Text size="1" color="gray" className="ml-2">
                      {t("settings.summary.statsGrid.entryCount", {
                        count: row?.entry_count ?? 0,
                      })}
                    </Text>
                  </button>
                </Flex>
                {clusters.length > 0 ? (
                  <Flex direction="column" gap="1">
                    {clusters.map((c) => (
                      <button
                        key={c.id}
                        type="button"
                        onClick={() => openDay(d)}
                        className="flex items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-(--gray-a3) cursor-pointer"
                      >
                        <Badge
                          size="1"
                          color={STATUS_COLORS[c.status] ?? "gray"}
                        >
                          {t(statusLabelKey(c.status))}
                        </Badge>
                        <Text size="2" className="flex-1 truncate">
                          {c.title}
                        </Text>
                        <Flex align="center" gap="1" className="shrink-0">
                          {c.apps.slice(0, 3).map((a) => (
                            <AppIcon key={a} appName={a} size={14} />
                          ))}
                        </Flex>
                        <Text
                          size="1"
                          color="gray"
                          className="shrink-0 tabular-nums w-16 text-right"
                        >
                          {formatDurationMs(c.total_duration_ms, t)}
                        </Text>
                      </button>
                    ))}
                  </Flex>
                ) : (
                  <Flex align="center" gap="2" className="px-2 py-1.5">
                    <Text size="1" color="gray">
                      {t("settings.summary.weekView.notOrganized")}
                    </Text>
                    <Button
                      size="1"
                      variant="ghost"
                      onClick={() => organizeDay(d)}
                      loading={organizing.has(d)}
                      className="cursor-pointer"
                    >
                      <IconSparkles size={12} />
                      {t("settings.summary.weekView.organize")}
                    </Button>
                  </Flex>
                )}
              </Box>
            );
          })}
        </Flex>
      </Card>
    </Flex>
  );
}
