// Task cluster status helpers shared by the day view card and week overview.
// Status values are canonical backend enum strings; labels resolve via i18n.

export const STATUS_OPTIONS = ["进行中", "完成", "卡住", "已搁置"]; // i18n-ignore (backend status enum values)

export const STATUS_COLORS: Record<
  string,
  "blue" | "green" | "amber" | "gray"
> = {
  进行中: "blue", // i18n-ignore (backend status enum value)
  完成: "green", // i18n-ignore (backend status enum value)
  卡住: "amber", // i18n-ignore (backend status enum value)
  已搁置: "gray", // i18n-ignore (backend status enum value)
};

export const STATUS_LABEL_KEYS: Record<string, string> = {
  进行中: "settings.summary.cluster.status.inProgress", // i18n-ignore (backend status enum value)
  完成: "settings.summary.cluster.status.done", // i18n-ignore (backend status enum value)
  卡住: "settings.summary.cluster.status.blocked", // i18n-ignore (backend status enum value)
  已搁置: "settings.summary.cluster.status.shelved", // i18n-ignore (backend status enum value)
};

export function statusLabelKey(status: string): string {
  return STATUS_LABEL_KEYS[status] ?? "settings.summary.cluster.status.unknown";
}
