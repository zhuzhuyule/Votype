import { useTranslation } from "react-i18next";
import { Button, Flex, SegmentedControl, Text } from "@radix-ui/themes";
import { IconChevronLeft, IconChevronRight } from "@tabler/icons-react";
import {
  formatPeriodRange,
  periodRange,
  shiftIsoDate,
  todayIsoDate,
} from "../summaryDate";
import { useSummaryStore } from "../stores/summaryStore";
import type { ViewMode } from "../summaryTypes";

export function PeriodSelector() {
  const { t } = useTranslation();
  const { viewMode, selectedDate, setViewMode, setSelectedDate } =
    useSummaryStore();

  const { startTs, endTs } = periodRange(selectedDate, viewMode);
  const nowTs = Math.floor(Date.now() / 1000);
  const isCurrentPeriod = nowTs >= startTs && nowTs <= endTs;
  const nextDisabled = endTs >= nowTs;

  return (
    <Flex align="center" gap="3" wrap="wrap">
      <SegmentedControl.Root
        value={viewMode}
        onValueChange={(v) => setViewMode(v as ViewMode)}
        size="1"
      >
        <SegmentedControl.Item value="day">
          {t("settings.summary.period.day")}
        </SegmentedControl.Item>
        <SegmentedControl.Item value="week">
          {t("settings.summary.period.week")}
        </SegmentedControl.Item>
        <SegmentedControl.Item value="month">
          {t("settings.summary.period.month")}
        </SegmentedControl.Item>
      </SegmentedControl.Root>

      <Flex align="center" gap="1">
        <Button
          variant="ghost"
          size="1"
          onClick={() =>
            setSelectedDate(shiftIsoDate(selectedDate, viewMode, -1))
          }
          aria-label={t("settings.summary.period.prevAria")}
          className="cursor-pointer"
        >
          <IconChevronLeft size={16} />
        </Button>
        <Text
          size="2"
          weight="medium"
          className="tabular-nums text-center min-w-[168px]"
        >
          {formatPeriodRange(selectedDate, viewMode)}
        </Text>
        <Button
          variant="ghost"
          size="1"
          disabled={nextDisabled}
          onClick={() =>
            setSelectedDate(shiftIsoDate(selectedDate, viewMode, 1))
          }
          aria-label={t("settings.summary.period.nextAria")}
          className="cursor-pointer"
        >
          <IconChevronRight size={16} />
        </Button>
      </Flex>

      {!isCurrentPeriod && (
        <Button
          variant="soft"
          size="1"
          onClick={() => setSelectedDate(todayIsoDate())}
          className="cursor-pointer"
        >
          {t(`settings.summary.period.current.${viewMode}`)}
        </Button>
      )}
    </Flex>
  );
}
