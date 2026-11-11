import { Button } from "@radix-ui/themes";
import { IconUpload } from "@tabler/icons-react";
import React from "react";
import { useTranslation } from "react-i18next";
import { pickAndTranscribeFiles, useFileImportStore } from "./transcribeFiles";

export const FileImportButton: React.FC = () => {
  const { t } = useTranslation();
  const importing = useFileImportStore((state) => state.importing);
  const progress = useFileImportStore((state) => state.progress);

  const label = importing
    ? progress
      ? progress.stage === "reading"
        ? t("dashboard.fileImport.readingFile", {
            current: progress.current,
            total: progress.total,
          })
        : t("dashboard.fileImport.importingProgress", {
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
      onClick={() => void pickAndTranscribeFiles()}
    >
      <IconUpload size={14} />
      {label}
    </Button>
  );
};
