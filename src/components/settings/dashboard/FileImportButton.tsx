import { Button } from "@radix-ui/themes";
import { IconUpload } from "@tabler/icons-react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";

interface FileTranscriptionProgress {
  current: number;
  total: number;
  fileName: string;
  path: string;
}

interface FileTranscriptionItemResult {
  path: string;
  fileName: string;
  historyId?: number | null;
  text?: string | null;
  error?: string | null;
}

const IMPORT_EXTENSIONS = [
  "mp3",
  "wav",
  "m4a",
  "aac",
  "flac",
  "ogg",
  "mp4",
  "mov",
  "webm",
];

export const FileImportButton: React.FC = () => {
  const { t } = useTranslation();
  const [importing, setImporting] = useState(false);
  const [progress, setProgress] = useState<FileTranscriptionProgress | null>(
    null,
  );

  useEffect(() => {
    let active = true;
    const unlistenPromise = listen<FileTranscriptionProgress>(
      "file-transcription-progress",
      (event) => {
        if (active) {
          setProgress(event.payload);
        }
      },
    );

    return () => {
      active = false;
      unlistenPromise.then((unlisten) => unlisten());
    };
  }, []);

  const handleImport = async () => {
    if (importing) return;

    try {
      const selected = await open({
        multiple: true,
        filters: [
          {
            name: t("dashboard.fileImport.filterName"),
            extensions: IMPORT_EXTENSIONS,
          },
        ],
      });

      const paths = Array.isArray(selected)
        ? selected
        : selected
          ? [selected]
          : [];
      if (paths.length === 0) return;

      setImporting(true);
      setProgress(null);

      const results = await invoke<FileTranscriptionItemResult[]>(
        "transcribe_audio_files",
        { paths },
      );

      const succeeded = results.filter((r) => !r.error).length;
      const failedItems = results.filter((r) => Boolean(r.error));

      if (failedItems.length === 0 && succeeded > 0) {
        toast.success(
          t("dashboard.fileImport.successCount", { count: succeeded }),
        );
      } else if (succeeded > 0 && failedItems.length > 0) {
        toast.warning(
          t("dashboard.fileImport.partialSummary", {
            succeeded,
            failed: failedItems.length,
          }),
        );
      } else if (failedItems.length > 0) {
        const detail = failedItems[0]?.error;
        toast.error(
          detail
            ? t("dashboard.fileImport.failedWithDetail", { error: detail })
            : t("dashboard.fileImport.failed"),
        );
      }
    } catch (error) {
      toast.error(
        t("dashboard.fileImport.failedWithDetail", {
          error: error instanceof Error ? error.message : String(error),
        }),
      );
    } finally {
      setImporting(false);
      setProgress(null);
    }
  };

  const label = importing
    ? progress
      ? t("dashboard.fileImport.importingProgress", {
          current: progress.current,
          total: progress.total,
        })
      : t("dashboard.fileImport.importing")
    : t("dashboard.fileImport.button");

  return (
    <Button
      size="1"
      variant="soft"
      color="gray"
      disabled={importing}
      onClick={handleImport}
    >
      <IconUpload size={14} />
      {label}
    </Button>
  );
};
