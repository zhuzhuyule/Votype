import { invoke } from "@tauri-apps/api/core";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { useCallback, useState } from "react";
import type { PeriodSelection, Summary, SummaryStats } from "../summaryTypes";

export function useSummary() {
  const [stats, setStats] = useState<SummaryStats | null>(null);
  const [loading, setLoading] = useState(false);

  const loadStats = useCallback(async (selection: PeriodSelection) => {
    setLoading(true);
    try {
      const result = await invoke<SummaryStats>("get_summary_stats", {
        periodType: selection.type,
        startTs: selection.startTs,
        endTs: selection.endTs,
      });
      setStats(result);
    } catch (error) {
      console.error("Failed to load stats:", error);
    } finally {
      setLoading(false);
    }
  }, []);

  /**
   * Lazily resolve/create the persisted summary row only when the user exports,
   * so normal day/week/month browsing stays completely read-only.
   */
  const exportPeriodSummary = useCallback(
    async (selection: PeriodSelection, format: "markdown" | "json") => {
      const summary = await invoke<Summary>("get_or_create_summary", {
        periodType: selection.type,
        startTs: selection.startTs,
        endTs: selection.endTs,
      });
      const content = await invoke<string>("export_summary", {
        summaryId: summary.id,
        format,
      });
      await writeText(content);
    },
    [],
  );

  return {
    stats,
    loading,
    loadStats,
    exportPeriodSummary,
  };
}
