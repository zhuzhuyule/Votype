import type { ViewMode } from "./summaryTypes";

/**
 * Local-timezone date helpers for the Summary page.
 *
 * All dates are `YYYY-MM-DD` strings interpreted in the user's local timezone.
 * Never use `Date#toISOString()` here: it converts to UTC and shifts the
 * calendar day for any non-UTC timezone (e.g. before 08:00 in UTC+8).
 * Weeks start on Monday.
 */

export function toIsoDate(d: Date): string {
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, "0");
  const day = String(d.getDate()).padStart(2, "0");
  return `${y}-${m}-${day}`;
}

/** Parse `YYYY-MM-DD` as local midnight. */
export function parseIsoDate(iso: string): Date {
  const [y, m, d] = iso.split("-").map(Number);
  return new Date(y, (m || 1) - 1, d || 1);
}

export function todayIsoDate(): string {
  return toIsoDate(new Date());
}

/** Monday of the week containing `d` (local midnight). */
export function startOfWeek(d: Date): Date {
  const start = new Date(d.getFullYear(), d.getMonth(), d.getDate());
  const offset = (start.getDay() + 6) % 7; // Mon=0 … Sun=6
  start.setDate(start.getDate() - offset);
  return start;
}

export function weekDates(iso: string): string[] {
  const start = startOfWeek(parseIsoDate(iso));
  return Array.from({ length: 7 }, (_, i) => {
    const x = new Date(start);
    x.setDate(start.getDate() + i);
    return toIsoDate(x);
  });
}

export function monthDates(iso: string): string[] {
  const d = parseIsoDate(iso);
  const year = d.getFullYear();
  const month = d.getMonth();
  const last = new Date(year, month + 1, 0).getDate();
  return Array.from({ length: last }, (_, i) =>
    toIsoDate(new Date(year, month, i + 1)),
  );
}

/** Number of empty cells before day 1 in a Monday-first calendar grid. */
export function monthLeadingBlanks(iso: string): number {
  const d = parseIsoDate(iso);
  const first = new Date(d.getFullYear(), d.getMonth(), 1);
  return (first.getDay() + 6) % 7;
}

export function shiftIsoDate(
  iso: string,
  mode: ViewMode,
  delta: number,
): string {
  const d = parseIsoDate(iso);
  if (mode === "day") d.setDate(d.getDate() + delta);
  else if (mode === "week") d.setDate(d.getDate() + delta * 7);
  else {
    // Anchor to day 1 so e.g. Jan 31 + 1 month does not overflow into March.
    d.setDate(1);
    d.setMonth(d.getMonth() + delta);
  }
  return toIsoDate(d);
}

export function formatPeriodRange(iso: string, mode: ViewMode): string {
  if (mode === "day") return iso;
  if (mode === "week") {
    const dates = weekDates(iso);
    return `${dates[0]} ~ ${dates[6]}`;
  }
  const d = parseIsoDate(iso);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}`;
}

/** Inclusive unix-second range for the period containing `iso`. */
export function periodRange(
  iso: string,
  mode: ViewMode,
): { startTs: number; endTs: number } {
  const anchor = parseIsoDate(iso);
  let start: Date;
  let endExclusive: Date;
  if (mode === "day") {
    start = anchor;
    endExclusive = new Date(anchor);
    endExclusive.setDate(anchor.getDate() + 1);
  } else if (mode === "week") {
    start = startOfWeek(anchor);
    endExclusive = new Date(start);
    endExclusive.setDate(start.getDate() + 7);
  } else {
    start = new Date(anchor.getFullYear(), anchor.getMonth(), 1);
    endExclusive = new Date(anchor.getFullYear(), anchor.getMonth() + 1, 1);
  }
  return {
    startTs: Math.floor(start.getTime() / 1000),
    endTs: Math.floor(endExclusive.getTime() / 1000) - 1,
  };
}
