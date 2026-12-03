import { Box, Flex, Grid, Text, Tooltip } from "@radix-ui/themes";
import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { AppIcon } from "../../../shared/AppIcon";
import { Card } from "../../../ui/Card";
import type { SummaryStats } from "../summaryTypes";

interface DistributionSectionProps {
  stats: SummaryStats | null;
}

const TOP_APPS = 5;

export function DistributionSection({ stats }: DistributionSectionProps) {
  const { t } = useTranslation();

  const apps = useMemo(() => {
    const entries = Object.entries(stats?.by_app ?? {}).sort(
      (a, b) => b[1].count - a[1].count,
    );
    const total = entries.reduce((s, [, v]) => s + v.count, 0);
    const top = entries.slice(0, TOP_APPS);
    const restCount = entries
      .slice(TOP_APPS)
      .reduce((s, [, v]) => s + v.count, 0);
    return { top, restCount, total };
  }, [stats]);

  const hours = stats?.by_hour ?? [];
  const maxHour = Math.max(1, ...hours);

  return (
    <Grid columns={{ initial: "1", md: "2" }} gap="3">
      <Card>
        <Text size="2" weight="medium" className="block mb-3">
          {t("settings.summary.distribution.apps")}
        </Text>
        {apps.total === 0 ? (
          <Text size="1" color="gray">
            {t("settings.summary.distribution.noData")}
          </Text>
        ) : (
          <Flex direction="column" gap="2">
            {apps.top.map(([name, v]) => (
              <AppRow
                key={name}
                name={name}
                count={v.count}
                pct={(v.count / apps.total) * 100}
              />
            ))}
            {apps.restCount > 0 && (
              <AppRow
                name={null}
                label={t("settings.summary.distribution.otherApps")}
                count={apps.restCount}
                pct={(apps.restCount / apps.total) * 100}
              />
            )}
          </Flex>
        )}
      </Card>

      <Card>
        <Text size="2" weight="medium" className="block mb-3">
          {t("settings.summary.distribution.hours")}
        </Text>
        <Flex align="end" gap="1" className="h-24">
          {Array.from({ length: 24 }, (_, h) => {
            const v = hours[h] ?? 0;
            return (
              <Tooltip
                key={h}
                content={`${String(h).padStart(2, "0")}:00 · ${t(
                  "settings.summary.statsGrid.entryCount",
                  { count: v },
                )}`}
              >
                <Box
                  className={
                    "flex-1 rounded-sm " +
                    (v > 0 ? "bg-(--accent-a8)" : "bg-(--gray-a3)")
                  }
                  style={{
                    height:
                      v > 0 ? `${Math.max((v / maxHour) * 100, 8)}%` : "3px",
                  }}
                />
              </Tooltip>
            );
          })}
        </Flex>
        <Flex justify="between" mt="1">
          {[0, 6, 12, 18, 24].map((h) => (
            <Text key={h} size="1" color="gray" className="tabular-nums">
              {String(h).padStart(2, "0")}
            </Text>
          ))}
        </Flex>
      </Card>
    </Grid>
  );
}

function AppRow({
  name,
  label,
  count,
  pct,
}: {
  name: string | null;
  label?: string;
  count: number;
  pct: number;
}) {
  return (
    <Flex align="center" gap="2">
      {name ? (
        <AppIcon appName={name} size={16} />
      ) : (
        <Box className="w-4 h-4 shrink-0" />
      )}
      <Text size="1" className="w-24 truncate">
        {label ?? name}
      </Text>
      <Box className="flex-1 h-1.5 rounded-full bg-(--gray-a3) overflow-hidden">
        <Box
          className="h-full rounded-full bg-(--accent-a8)"
          style={{ width: `${Math.max(pct, 2)}%` }}
        />
      </Box>
      <Text size="1" color="gray" className="w-16 text-right tabular-nums">
        {Math.round(pct)}% · {count}
      </Text>
    </Flex>
  );
}
