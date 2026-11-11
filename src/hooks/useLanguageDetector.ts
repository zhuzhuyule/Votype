import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { LANGUAGE_DETECTION_MODEL, modelFile } from "@handy-computer/models";
import { formatModelSize } from "../lib/utils/format";
import type { DownloadProgress } from "../lib/types";

/** Download id of the spoken-language detector (`LANGUAGE_DETECTOR_ID` in Rust). */
export const LANGUAGE_DETECTOR_ID = "language-detector";

/** Formatted download size of the standalone language detector. */
export const LANGUAGE_DETECTOR_SIZE = formatModelSize(
  modelFile(LANGUAGE_DETECTION_MODEL).size / (1024 * 1024),
);

export const useLanguageDetector = () => {
  const [downloaded, setDownloaded] = useState<boolean | null>(null);
  const [downloading, setDownloading] = useState(false);
  const [percent, setPercent] = useState(0);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      const result = await invoke<boolean>("is_language_detector_downloaded");
      setDownloaded(result);
    } catch (e) {
      console.error("Failed to check language detector status:", e);
    }
  }, []);

  useEffect(() => {
    refresh();

    const unlistenProgress = listen<DownloadProgress>(
      "model-download-progress",
      (event) => {
        if (event.payload.model_id !== LANGUAGE_DETECTOR_ID) return;
        setDownloading(true);
        setPercent(Math.round(event.payload.percentage));
      },
    );

    const unlistenComplete = listen<string>(
      "model-download-complete",
      (event) => {
        if (event.payload !== LANGUAGE_DETECTOR_ID) return;
        setDownloading(false);
        setPercent(100);
        setError(null);
        refresh();
      },
    );

    const unlistenFailed = listen<{ model_id: string; error: string }>(
      "model-download-failed",
      (event) => {
        if (event.payload.model_id !== LANGUAGE_DETECTOR_ID) return;
        setDownloading(false);
        setError(event.payload.error);
        refresh();
      },
    );

    return () => {
      unlistenProgress.then((fn) => fn());
      unlistenComplete.then((fn) => fn());
      unlistenFailed.then((fn) => fn());
    };
  }, [refresh]);

  const download = useCallback(async () => {
    setError(null);
    setDownloading(true);
    setPercent(0);
    try {
      await invoke("download_language_detector");
    } catch (e) {
      setError(String(e));
    } finally {
      setDownloading(false);
      await refresh();
    }
  }, [refresh]);

  return {
    downloaded,
    downloading,
    percent,
    error,
    download,
    refresh,
  };
};
