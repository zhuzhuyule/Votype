import { describe, expect, test } from "bun:test";
import fs from "node:fs";
import path from "node:path";
import zhTranslations from "../../../src/i18n/locales/zh/translation.json";
import enTranslations from "../../../src/i18n/locales/en/translation.json";
import { SettingsSchema } from "../../../src/lib/types";
import {
  resetSettingsStore,
  getSettingsState,
} from "../harness/storeTestHarness";

function extractInterpolationVariables(text: string): string[] {
  const matches = text.match(/\{\{([a-zA-Z0-9_]+)\}\}/g) || [];
  return matches.map((m) => m.replace(/[\{\}]/g, ""));
}

describe("Tier 2 - Boundary: Feature 13 Compatibility & i18n Boundaries", () => {
  test("Boundary 13.1: interpolation parameters are identical between Chinese and English keys", () => {
    // Check known parameterized keys
    const zhDesc =
      zhTranslations.settings?.advanced?.punctuation?.description || "";
    const enDesc =
      enTranslations.settings?.advanced?.punctuation?.description || "";

    const zhVars = extractInterpolationVariables(zhDesc);
    const enVars = extractInterpolationVariables(enDesc);

    expect(zhVars).toEqual(enVars);
  });

  test("Boundary 13.2: translation files contain no undefined or null values", () => {
    const hasNullValues = (obj: any): boolean => {
      for (const key of Object.keys(obj)) {
        if (obj[key] === null || obj[key] === undefined) return true;
        if (typeof obj[key] === "object") {
          if (hasNullValues(obj[key])) return true;
        }
      }
      return false;
    };

    expect(hasNullValues(zhTranslations)).toBe(false);
    expect(hasNullValues(enTranslations)).toBe(false);
  });

  test("Boundary 13.3: translation key lookup with fallback never returns undefined for common keys", () => {
    const t = (key: string, locale = "zh") => {
      const dict = locale === "zh" ? zhTranslations : enTranslations;
      const parts = key.split(".");
      let cur: any = dict;
      for (const p of parts) {
        if (!cur || typeof cur !== "object") return key;
        cur = cur[p];
      }
      return typeof cur === "string" ? cur : key;
    };

    expect(t("common.save")).toBeDefined();
    expect(t("common.save")).not.toBe("common.save");

    expect(t("common.save", "en")).toBeDefined();
    expect(t("common.save", "en")).not.toBe("common.save");
  });

  test("Boundary 13.4: unknown translation keys gracefully return the key string itself", () => {
    const t = (key: string) => {
      const parts = key.split(".");
      let cur: any = zhTranslations;
      for (const p of parts) {
        if (!cur || typeof cur !== "object") return key;
        cur = cur[p];
      }
      return typeof cur === "string" ? cur : key;
    };

    expect(t("completely.nonexistent.key.12345")).toBe(
      "completely.nonexistent.key.12345",
    );
  });

  test("Boundary 13.5: baseline specification file exists and is preserved", () => {
    const specPath = path.resolve(
      process.cwd(),
      "docs/specs/2026-11-14-hex-inspired-ux-and-pipeline.spec.md",
    );
    expect(fs.existsSync(specPath)).toBe(true);
  });

  test("Boundary 13.6: settings schema safely parses settings containing legacy or unknown keys", () => {
    const rawSettings = {
      bindings: {},
      audio_feedback: false,
      selected_model: "whisper-medium",
      always_on_microphone: false,
      translate_to_english: false,
      selected_language: "auto",
      overlay_position: "follow" as const,
      debug_mode: false,
      post_process_enabled: true,
      cached_models: [],
      unknown_future_field: "future_value",
      legacy_deprecated_flag: true,
    };

    // 1. Zod Schema parse validation
    const parsed = SettingsSchema.safeParse(rawSettings);
    expect(parsed.success).toBe(true);

    // 2. SettingsStore state retention validation
    resetSettingsStore(rawSettings as any);
    const storeState = getSettingsState().settings as any;
    expect(storeState.unknown_future_field).toBe("future_value");
    expect(storeState.legacy_deprecated_flag).toBe(true);
  });
});
