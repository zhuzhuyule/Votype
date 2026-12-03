import { Grid, Text } from "@radix-ui/themes";
import { useTranslation } from "react-i18next";
import { Card } from "../../../ui/Card";
import {
  formatDurationMs,
  formatNumber,
  TYPING_CHARS_PER_MINUTE,
  typingEquivalentMs,
} from "../summaryFormat";
import type { ViewMode } from "../summaryTypes";

interface SummaryStatsGridProps {
  mode: ViewMode;
  entries: number;
  durationMs: number;
  chars: number;
  /** Number of days with at least one recording (used in week / month mode). */
  activeDays?: number;
  /** Real LLM call count (used in day mode). */
  llmCalls?: number;
}

export function SummaryStatsGrid({
  mode,
  entries,
  durationMs,
  chars,
  activeDays = 0,
  llmCalls = 0,
}: SummaryStatsGridProps) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;

  const isMultiDay = mode === "week" || mode === "month";
  const divisor = isMultiDay ? Math.max(1, activeDays) : Math.max(1, entries);

  const entriesHint = isMultiDay
    ? t("settings.summary.statsGrid.activeDays", { count: activeDays })
    : llmCalls > 0
      ? t("settings.summary.statsGrid.llmCalls", { count: llmCalls })
      : undefined;

  const durationHint =
    entries > 0
      ? t(
          isMultiDay
            ? "settings.summary.statsGrid.dailyAvg"
            : "settings.summary.statsGrid.perEntryAvg",
          { value: formatDurationMs(durationMs / divisor, t) },
        )
      : undefined;

  const charsHint =
    entries > 0
      ? t(
          isMultiDay
            ? "settings.summary.statsGrid.dailyAvg"
            : "settings.summary.statsGrid.perEntryAvg",
          { value: formatNumber(Math.round(chars / divisor), locale) },
        )
      : undefined;

  return (
    <Grid columns={{ initial: "2", md: "4" }} gap="3">
      <StatTile
        label={t("settings.summary.statsGrid.entries")}
        value={formatNumber(entries, locale)}
        hint={entriesHint}
      />
      <StatTile
        label={t("settings.summary.statsGrid.duration")}
        value={formatDurationMs(durationMs, t)}
        hint={durationHint}
      />
      <StatTile
        label={t("settings.summary.statsGrid.chars")}
        value={formatNumber(chars, locale)}
        hint={charsHint}
      />
      <StatTile
        label={t("settings.summary.statsGrid.typingEquivalent")}
        value={formatDurationMs(typingEquivalentMs(chars), t)}
        hint={t("settings.summary.statsGrid.typingHint", {
          speed: TYPING_CHARS_PER_MINUTE,
        })}
      />
    </Grid>
  );
}

function StatTile({
  label,
  value,
  hint,
}: {
  label: string;
  value: string;
  hint?: string;
}) {
  return (
    <Card className="p-4">
      <Text size="1" color="gray" className="block">
        {label}
      </Text>
      <Text size="6" weight="bold" className="block mt-1 tabular-nums">
        {value}
      </Text>
      {hint && (
        <Text size="1" color="gray" className="block mt-1 opacity-80">
          {hint}
        </Text>
      )}
    </Card>
  );
}
