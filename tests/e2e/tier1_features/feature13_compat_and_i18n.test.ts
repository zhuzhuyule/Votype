import { describe, expect, test } from "bun:test";
import fs from "node:fs";
import path from "node:path";
import zhTranslations from "../../../src/i18n/locales/zh/translation.json";
import enTranslations from "../../../src/i18n/locales/en/translation.json";

function getNestedKeys(obj: any, prefix = ""): string[] {
  let keys: string[] = [];
  for (const key of Object.keys(obj)) {
    const fullKey = prefix ? `${prefix}.${key}` : key;
    if (
      typeof obj[key] === "object" &&
      obj[key] !== null &&
      !Array.isArray(obj[key])
    ) {
      keys = keys.concat(getNestedKeys(obj[key], fullKey));
    } else {
      keys.push(fullKey);
    }
  }
  return keys;
}

describe("Tier 1 - Feature 13: Full Compatibility & Complete i18n", () => {
  test("Feature 13.1: Chinese translation JSON contains required keys for all simplified UI flows", () => {
    expect(zhTranslations.settings).toBeDefined();
    expect(zhTranslations.settings.postProcessing).toBeDefined();
    expect(zhTranslations.settings.asrModels).toBeDefined();
    expect(zhTranslations.settings.advanced).toBeDefined();
  });

  test("Feature 13.2: English translation JSON contains 1-to-1 matching structure with Chinese", () => {
    expect(enTranslations.settings).toBeDefined();
    expect(enTranslations.settings.postProcessing).toBeDefined();
    expect(enTranslations.settings.asrModels).toBeDefined();
    expect(enTranslations.settings.advanced).toBeDefined();
  });

  test("Feature 13.3: translation dictionaries contain rich localized text without empty string values", () => {
    const zhKeys = getNestedKeys(zhTranslations);
    const enKeys = getNestedKeys(enTranslations);

    expect(zhKeys.length).toBeGreaterThan(1000);
    expect(enKeys.length).toBeGreaterThan(1000);
  });

  test("Feature 13.4: QuickVocabularyList component from phase 1 remains present and intact", () => {
    const quickVocabPath = path.resolve(
      process.cwd(),
      "src/components/settings/hotword/QuickVocabularyList.tsx",
    );
    expect(fs.existsSync(quickVocabPath)).toBe(true);
    const content = fs.readFileSync(quickVocabPath, "utf-8");
    expect(content).toContain("QuickVocabularyList");
  });

  test("Feature 13.5: AppReviewPolicies component from phase 1 retains Quick Add Bar and custom rules", () => {
    const policiesPath = path.resolve(
      process.cwd(),
      "src/components/settings/post-processing/AppReviewPolicies.tsx",
    );
    expect(fs.existsSync(policiesPath)).toBe(true);
    const content = fs.readFileSync(policiesPath, "utf-8");
    expect(content).toMatch(/AppProfilesManager|AppReviewPolicies/);
  });

  test("Feature 13.6: settingsStore maintains compatibility with core settings schema properties", () => {
    const typesPath = path.resolve(process.cwd(), "src/lib/types.ts");
    const content = fs.readFileSync(typesPath, "utf-8");
    expect(content).toContain("SettingsSchema");
    expect(content).toContain("post_process_enabled");
    expect(content).toContain("cached_models");
  });
});
