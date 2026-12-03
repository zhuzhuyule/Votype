import type { TFunction } from "i18next";

/** Typing speed used for the "typing equivalent" estimate (chars / minute). */
export const TYPING_CHARS_PER_MINUTE = 50;

/** Human readable duration: "45 秒" / "12 分钟" / "1 小时 5 分". */
export function formatDurationMs(ms: number, t: TFunction): string {
  const totalSeconds = Math.max(0, Math.round(ms / 1000));
  if (totalSeconds < 60) {
    return t("settings.summary.format.seconds", { count: totalSeconds });
  }
  const totalMinutes = Math.round(totalSeconds / 60);
  if (totalMinutes < 60) {
    return t("settings.summary.format.minutes", { count: totalMinutes });
  }
  const h = Math.floor(totalMinutes / 60);
  const m = totalMinutes % 60;
  return m === 0
    ? t("settings.summary.format.hours", { count: h })
    : t("settings.summary.format.hoursMinutes", { h, m });
}

/** Minutes it would take to type `chars` characters by hand. */
export function typingEquivalentMs(chars: number): number {
  return (chars / TYPING_CHARS_PER_MINUTE) * 60_000;
}

export function formatNumber(n: number, locale?: string): string {
  return new Intl.NumberFormat(locale).format(n);
}

/** Short weekday name in the UI language, e.g. "周一" / "Mon". */
export function weekdayShort(date: Date, locale?: string): string {
  return new Intl.DateTimeFormat(locale, { weekday: "short" }).format(date);
}
