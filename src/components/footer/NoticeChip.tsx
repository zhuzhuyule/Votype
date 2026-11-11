import React, { useEffect } from "react";
import { useTranslation } from "react-i18next";
import { NoticeBadgeIcon } from "../icons/NoticeBadgeIcon";
import { useNoticeStore } from "../../stores/noticeStore";

/** Counts active background notices and toggles the footer notice panel. */
const NoticeChip: React.FC = () => {
  const { t } = useTranslation();
  const backendNotices = useNoticeStore((s) => s.notices);
  const local = useNoticeStore((s) => s.local);
  const panelOpen = useNoticeStore((s) => s.panelOpen);
  const openPanel = useNoticeStore((s) => s.openPanel);
  const hide = useNoticeStore((s) => s.hide);
  const setFooterShown = useNoticeStore((s) => s.setFooterShown);

  useEffect(() => {
    setFooterShown(true);
    return () => setFooterShown(false);
  }, [setFooterShown]);

  const notices = [...backendNotices, ...local.filter((n) => n.kept)];
  if (notices.length === 0) return null;

  const errors = notices.filter((notice) => notice.level === "error").length;
  const warnings = notices.length - errors;
  const errorText = t(errors === 1 ? "notices.errorOne" : "notices.errorMany", {
    n: errors,
  });
  const warningText = t(
    warnings === 1 ? "notices.warningOne" : "notices.warningMany",
    { n: warnings },
  );
  const chipText =
    errors > 0 && warnings > 0
      ? t("notices.errorsAndWarnings", {
          errors: errorText,
          warnings: warningText,
        })
      : errors > 0
        ? errorText
        : warningText;

  return (
    <button
      type="button"
      data-notices
      aria-expanded={panelOpen}
      onClick={panelOpen ? hide : openPanel}
      className="flex shrink-0 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-sm text-(--gray-11) transition-colors hover:text-(--gray-12) focus:outline-none"
    >
      <NoticeBadgeIcon
        className={`h-3 w-3 ${errors > 0 ? "text-red-500" : "text-amber-500"}`}
      />
      {chipText}
    </button>
  );
};

export default NoticeChip;
