import { describe, expect, test } from "bun:test";
import {
  formatPeriodRange,
  monthDates,
  monthLeadingBlanks,
  parseIsoDate,
  periodRange,
  shiftIsoDate,
  startOfWeek,
  toIsoDate,
  weekDates,
} from "../src/components/settings/summary/summaryDate";

describe("summaryDate", () => {
  test("toIsoDate uses the local calendar day, not UTC", () => {
    // 00:30 local time must stay on the same local day (UTC+8 would shift
    // this to the previous day with toISOString()).
    expect(toIsoDate(new Date(2026, 10, 15, 0, 30))).toBe("2026-11-15");
    expect(toIsoDate(new Date(2026, 10, 15, 23, 59))).toBe("2026-11-15");
  });

  test("parseIsoDate returns local midnight", () => {
    const d = parseIsoDate("2026-11-15");
    expect(d.getFullYear()).toBe(2026);
    expect(d.getMonth()).toBe(10);
    expect(d.getDate()).toBe(15);
    expect(d.getHours()).toBe(0);
  });

  test("weeks start on Monday", () => {
    // 2026-11-15 is a Sunday → its week is Mon 11-09 … Sun 11-15.
    expect(toIsoDate(startOfWeek(parseIsoDate("2026-11-15")))).toBe(
      "2026-11-09",
    );
    expect(weekDates("2026-11-15")).toEqual([
      "2026-11-09",
      "2026-11-10",
      "2026-11-11",
      "2026-11-12",
      "2026-11-13",
      "2026-11-14",
      "2026-11-15",
    ]);
    expect(weekDates("2026-11-09")[0]).toBe("2026-11-09");
    expect(formatPeriodRange("2026-11-11", "week")).toBe(
      "2026-11-09 ~ 2026-11-15",
    );
  });

  test("monthDates covers the whole month without shifting", () => {
    const dates = monthDates("2026-11-15");
    expect(dates.length).toBe(30);
    expect(dates[0]).toBe("2026-11-01");
    expect(dates[29]).toBe("2026-11-30");
  });

  test("monthLeadingBlanks aligns day 1 to a Monday-first grid", () => {
    // 2026-11-01 is a Sunday → 6 blanks; 2026-06-01 is a Monday → 0.
    expect(monthLeadingBlanks("2026-11-20")).toBe(6);
    expect(monthLeadingBlanks("2026-06-10")).toBe(0);
  });

  test("shiftIsoDate moves by day / week / month without overflow", () => {
    expect(shiftIsoDate("2026-11-15", "day", -1)).toBe("2026-11-14");
    expect(shiftIsoDate("2026-12-31", "day", 1)).toBe("2027-01-01");
    expect(shiftIsoDate("2026-11-15", "week", 1)).toBe("2026-11-22");
    expect(shiftIsoDate("2026-01-31", "month", 1)).toBe("2026-02-01");
  });

  test("periodRange returns inclusive local boundaries", () => {
    const day = periodRange("2026-11-15", "day");
    expect(day.endTs - day.startTs).toBe(24 * 3600 - 1);
    expect(day.startTs).toBe(
      Math.floor(new Date(2026, 10, 15).getTime() / 1000),
    );

    const week = periodRange("2026-11-15", "week");
    expect(week.startTs).toBe(
      Math.floor(new Date(2026, 10, 9).getTime() / 1000),
    );
    expect(week.endTs).toBe(
      Math.floor(new Date(2026, 10, 16).getTime() / 1000) - 1,
    );

    const month = periodRange("2026-11-15", "month");
    expect(month.startTs).toBe(
      Math.floor(new Date(2026, 10, 1).getTime() / 1000),
    );
    expect(month.endTs).toBe(
      Math.floor(new Date(2026, 11, 1).getTime() / 1000) - 1,
    );
  });
});
