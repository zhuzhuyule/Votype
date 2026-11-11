import { getCurrentWebview } from "@tauri-apps/api/webview";
import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { VotypeHand } from "./icons/VotypeHand";
import {
  IMPORT_EXTENSIONS,
  transcribeFiles,
} from "./settings/dashboard/transcribeFiles";

interface FileDropOverlayProps {
  onDropped: () => void;
}

const isSupportedMediaPath = (filePath: string): boolean => {
  const ext = filePath.split(".").pop()?.toLowerCase() ?? "";
  return IMPORT_EXTENSIONS.includes(ext);
};

export const FileDropOverlay: React.FC<FileDropOverlayProps> = ({
  onDropped,
}) => {
  const { t } = useTranslation();
  const [dragging, setDragging] = useState(false);

  useEffect(() => {
    const unlisten = getCurrentWebview().onDragDropEvent(async (event) => {
      const { payload } = event;
      if (payload.type === "enter") {
        setDragging(payload.paths.some(isSupportedMediaPath));
      } else if (payload.type === "leave") {
        setDragging(false);
      } else if (payload.type === "drop") {
        setDragging(false);
        const supported = payload.paths.filter(isSupportedMediaPath);
        if (supported.length === 0) return;
        onDropped();
        await transcribeFiles(supported);
      }
    });

    return () => {
      unlisten.then((fn) => fn());
    };
  }, [onDropped]);

  if (!dragging) return null;

  return (
    <div className="fixed inset-0 z-50 p-3 bg-[var(--color-background)]/85 backdrop-blur-sm pointer-events-none">
      <div className="h-full w-full flex flex-col items-center justify-center gap-3 rounded-xl border-2 border-dashed border-logo-primary text-center">
        <VotypeHand size={44} className="text-logo-primary" />
        <p className="text-base font-semibold">
          {t("dashboard.fileImport.dropTitle")}
        </p>
        <p className="text-sm text-gray-500">
          {t("dashboard.fileImport.dropDescription")}
        </p>
      </div>
    </div>
  );
};
