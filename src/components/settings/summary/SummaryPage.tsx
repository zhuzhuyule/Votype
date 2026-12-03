import {
  Box,
  Button,
  Dialog,
  DropdownMenu,
  Flex,
  IconButton,
} from "@radix-ui/themes";
import { IconDownload, IconHistory, IconX } from "@tabler/icons-react";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { useHistoryFocusStore } from "../../../stores/historyFocusStore";
import { useSummary } from "./hooks/useSummary";
import { useTaskClusters } from "./hooks/useTaskClusters";
import { FeedbackHistorySection } from "./panels/FeedbackHistorySection";
import { ClusteringModelSelector } from "./shared/ClusteringModelSelector";
import { PeriodSelector } from "./shared/PeriodSelector";
import { RegenerateButton } from "./shared/RegenerateButton";
import { useSummaryStore } from "./stores/summaryStore";
import { periodRange } from "./summaryDate";
import type { PeriodSelection, PeriodType, ViewMode } from "./summaryTypes";
import { DayView } from "./views/DayView";
import { MonthView } from "./views/MonthView";
import { WeekView } from "./views/WeekView";

function selectionFor(mode: ViewMode, isoDate: string): PeriodSelection {
  const { startTs, endTs } = periodRange(isoDate, mode);
  return { type: mode as PeriodType, startTs, endTs, label: isoDate };
}

export const SummaryPage: React.FC = () => {
  const { t } = useTranslation();
  const { viewMode, selectedDate } = useSummaryStore();
  const { stats, loading, loadStats, exportPeriodSummary } = useSummary();
  const [feedbackOpen, setFeedbackOpen] = useState(false);

  // Single shared instance: the header "regenerate" button and the day view
  // must observe the same cluster state, otherwise regenerating leaves the
  // list stale.
  const taskClusters = useTaskClusters(selectedDate);
  const { generate, generating } = taskClusters;
  const requestHistoryFocus = useHistoryFocusStore((s) => s.request);

  const selection = useMemo(
    () => selectionFor(viewMode, selectedDate),
    [viewMode, selectedDate],
  );

  useEffect(() => {
    void loadStats(selection);
  }, [selection, loadStats]);

  const handleExport = async (format: "markdown" | "json") => {
    try {
      await exportPeriodSummary(selection, format);
      toast.success(
        t("settings.summary.export.copied", { format: format.toUpperCase() }),
      );
    } catch (e) {
      toast.error(t("settings.summary.export.failed", { error: String(e) }));
    }
  };

  const navigateToHistory = (entryId: number, timestamp: number) => {
    requestHistoryFocus({ id: entryId, timestamp });
  };

  return (
    <Box className="w-full max-w-5xl mx-auto p-4">
      <Flex justify="between" align="center" mb="4" gap="3" wrap="wrap">
        <PeriodSelector />

        <Flex align="center" gap="2" wrap="wrap">
          {viewMode === "day" && (
            <>
              <ClusteringModelSelector />
              <RegenerateButton
                onRegenerate={() => generate(true)}
                loading={generating}
              />
            </>
          )}

          <DropdownMenu.Root>
            <DropdownMenu.Trigger>
              <Button
                variant="soft"
                size="1"
                color="gray"
                className="cursor-pointer"
              >
                <IconDownload size={14} />
                {t("settings.summary.actions.export")}
              </Button>
            </DropdownMenu.Trigger>
            <DropdownMenu.Content size="1">
              <DropdownMenu.Item onClick={() => handleExport("markdown")}>
                {t("settings.summary.export.markdown")}
              </DropdownMenu.Item>
              <DropdownMenu.Item onClick={() => handleExport("json")}>
                {t("settings.summary.export.json")}
              </DropdownMenu.Item>
            </DropdownMenu.Content>
          </DropdownMenu.Root>

          <Button
            variant="soft"
            size="1"
            color="gray"
            onClick={() => setFeedbackOpen(true)}
            className="cursor-pointer"
          >
            <IconHistory size={14} />
            {t("settings.summary.actions.feedbackHistory")}
          </Button>
        </Flex>
      </Flex>

      {viewMode === "day" && (
        <DayView
          stats={stats}
          statsLoading={loading}
          taskClusters={taskClusters}
          onNavigateToHistory={navigateToHistory}
        />
      )}
      {viewMode === "week" && <WeekView stats={stats} />}
      {viewMode === "month" && <MonthView stats={stats} />}

      <Dialog.Root open={feedbackOpen} onOpenChange={setFeedbackOpen}>
        <Dialog.Content maxWidth="480px">
          <Flex justify="between" align="center" mb="3">
            <Dialog.Title mb="0">
              {t("settings.summary.actions.feedbackHistory")}
            </Dialog.Title>
            <Dialog.Close>
              <IconButton size="1" variant="ghost" color="gray">
                <IconX size={16} />
              </IconButton>
            </Dialog.Close>
          </Flex>
          <Box className="max-h-[60vh] overflow-y-auto">
            <FeedbackHistorySection />
          </Box>
        </Dialog.Content>
      </Dialog.Root>
    </Box>
  );
};

export default SummaryPage;
