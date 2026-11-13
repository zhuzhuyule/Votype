import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { toast } from "sonner";
import { create } from "zustand";
import i18n from "../../../i18n";

export interface FileTranscriptionProgress {
  current: number;
  total: number;
  fileName: string;
  path: string;
  stage: "reading" | "transcribing";
}

export interface FileTranscriptionItemResult {
  path: string;
  fileName: string;
  historyId?: number | null;
  text?: string | null;
  error?: string | null;
}

export const IMPORT_EXTENSIONS = [
  "mp3",
  "wav",
  "m4a",
  "aac",
  "flac",
  "ogg",
  "opus",
  "mp4",
  "mov",
  "webm",
];

interface FileImportState {
  importing: boolean;
  progress: FileTranscriptionProgress | null;
}

export const useFileImportStore = create<FileImportState>()(() => ({
  importing: false,
  progress: null,
}));

export async function transcribeFiles(paths: string[]): Promise<void> {
  if (paths.length === 0 || useFileImportStore.getState().importing) {
    return;
  }

  useFileImportStore.setState({ importing: true, progress: null });
  const unlisten = await listen<FileTranscriptionProgress>(
    "file-transcription-progress",
    (event) => {
      useFileImportStore.setState({ progress: event.payload });
    },
  );

  try {
    const results = await invoke<FileTranscriptionItemResult[]>(
      "transcribe_audio_files",
      { paths },
    );

    const succeeded = results.filter((r) => !r.error).length;
    const failedItems = results.filter((r) => Boolean(r.error));
    const t = i18n.t.bind(i18n);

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
    const t = i18n.t.bind(i18n);
    toast.error(
      t("dashboard.fileImport.failedWithDetail", {
        error: error instanceof Error ? error.message : String(error),
      }),
    );
  } finally {
    unlisten();
    useFileImportStore.setState({ importing: false, progress: null });
  }
}

export async function pickAndTranscribeFiles(): Promise<void> {
  if (useFileImportStore.getState().importing) {
    return;
  }

  const selected = await open({
    multiple: true,
    filters: [
      {
        name: i18n.t("dashboard.fileImport.filterName"),
        extensions: IMPORT_EXTENSIONS,
      },
    ],
  });

  const paths = Array.isArray(selected) ? selected : selected ? [selected] : [];
  if (paths.length === 0) {
    return;
  }

  await transcribeFiles(paths);
}
