import { describe, expect, test, beforeEach } from "bun:test";
import { VOICE_MODEL_FIXTURES } from "../harness/fixtures";
import {
  resetSettingsStore,
  getSettingsState,
} from "../harness/storeTestHarness";
import {
  toggleSetValue,
  getTypeKey,
} from "../../../src/components/settings/asr-models/utils";
import {
  getRecommendedVoiceModelForLocale,
  getPairedPunctuationForModel,
  createVoiceModelFilterState,
  applyVoiceModelFilters,
  resetVoiceModelFilters,
} from "../harness/contractAdapters";

describe("Tier 2 - Boundary: Features 07, 08, 09 Voice Models, Punctuation & Filters", () => {
  beforeEach(() => {
    resetSettingsStore({
      punctuation_enabled: false,
    });
  });

  // -------------------------------------------------------------
  // Feature 07: Smart Recommendation Boundaries
  // -------------------------------------------------------------
  test("Boundary 7.1: unknown or unsupported locale falls back to multilingual default", () => {
    const rec1 = getRecommendedVoiceModelForLocale("xx-YY");
    expect(rec1.name).toContain("Whisper");

    const rec2 = getRecommendedVoiceModelForLocale(null as any);
    expect(rec2.name).toContain("Whisper");
  });

  test("Boundary 7.2: handles empty string locale gracefully", () => {
    const rec = getRecommendedVoiceModelForLocale("");
    expect(rec.name).toContain("Whisper");
  });

  test("Boundary 7.3: recommendation handles Cantonese / Yue specific dialect codes", () => {
    const rec = getRecommendedVoiceModelForLocale("yue-HK");
    expect(rec.name).toBe("SenseVoice Small");
  });

  test("Boundary 7.4: recommendation handles lowercase vs uppercase locale formats", () => {
    const recUpper = getRecommendedVoiceModelForLocale("ZH-CN");
    const recLower = getRecommendedVoiceModelForLocale("zh-cn");
    expect(recUpper.name).toBe(recLower.name);
  });

  test("Boundary 7.5: empty model catalog gracefully produces empty recommendation list", () => {
    const rec = getRecommendedVoiceModelForLocale("zh-CN", []);
    expect(rec).toBeNull();
  });

  // -------------------------------------------------------------
  // Feature 08: Paired Punctuation Boundaries
  // -------------------------------------------------------------
  test("Boundary 8.1: Whisper model with intrinsic punctuation does not enable external punctuation", () => {
    const model = VOICE_MODEL_FIXTURES.whisperMedium;
    const paired = getPairedPunctuationForModel(model);
    expect(paired).toBeNull();
  });

  test("Boundary 8.2: custom unknown ASR model without paired punct mapping does not crash", () => {
    const customModel = { id: "custom-asr-v1", name: "Custom ASR" };
    const paired = getPairedPunctuationForModel(customModel);
    expect(paired).toBeNull();
  });

  test("Boundary 8.3: disabling punctuation retains previous selected punctuation model in settings", () => {
    resetSettingsStore({
      punctuation_enabled: true,
      punctuation_model: "punct-zh-en-ct-transformer-2024-04-12-int8",
    });

    // Disable
    resetSettingsStore({
      punctuation_enabled: false,
    });

    expect(getSettingsState().settings.punctuation_enabled).toBe(false);
    expect(getSettingsState().settings.punctuation_model).toBe(
      "punct-zh-en-ct-transformer-2024-04-12-int8",
    );
  });

  test("Boundary 8.4: multiple activations of paired punctuation remain idempotent", () => {
    const punctId = VOICE_MODEL_FIXTURES.chineseSenseVoice.pairedPunctuationId;
    resetSettingsStore({
      punctuation_enabled: true,
      punctuation_model: punctId,
    });
    resetSettingsStore({
      punctuation_enabled: true,
      punctuation_model: punctId,
    });

    expect(getSettingsState().settings.punctuation_enabled).toBe(true);
    expect(getSettingsState().settings.punctuation_model).toBe(punctId);
  });

  test("Boundary 8.5: model identification handles hyphenated vs underscore formats (sense-voice vs sensevoice)", () => {
    expect(getTypeKey({ id: "sense-voice-small" } as any)).toBe("sensevoice");
    expect(getTypeKey({ id: "sensevoice_zh" } as any)).toBe("sensevoice");
    expect(getTypeKey({ id: "SenseVoice" } as any)).toBe("sensevoice");
    expect(getTypeKey({ id: "whisper-large" } as any)).toBe("whisper");
  });

  // -------------------------------------------------------------
  // Feature 09: Filter Simplification Boundaries
  // -------------------------------------------------------------
  test("Boundary 9.1: search query with special regex characters does not throw regex error", () => {
    const trickyQueries = [".*", "+", "?", "[a-z]", "(", ")", "^$", "\\d"];
    const models = [{ name: "Whisper (medium)", id: "whisper-medium" }];

    for (const q of trickyQueries) {
      expect(() => {
        applyVoiceModelFilters(models, {
          ...createVoiceModelFilterState(),
          searchQuery: q,
        });
      }).not.toThrow();
    }
  });

  test("Boundary 9.2: search query leading and trailing whitespace is automatically trimmed", () => {
    const models = [{ name: "SenseVoice Small", id: "sensevoice-small" }];
    const query = "   sensevoice   \n";

    const matches = applyVoiceModelFilters(models, {
      ...createVoiceModelFilterState(),
      searchQuery: query,
    });
    expect(matches.length).toBe(1);
  });

  test("Boundary 9.3: conflicting filter combinations yielding 0 results do not crash", () => {
    const models = [
      { id: "m1", languages: ["zh"], type: "whisper" },
      { id: "m2", languages: ["en"], type: "parakeet" },
    ];

    // Filter looking for Russian Parakeet (none exist)
    const filters = {
      ...createVoiceModelFilterState(),
      languageFilter: new Set(["ru"]),
      typeFilter: new Set(["parakeet"]),
    };
    const matches = applyVoiceModelFilters(models, filters);
    expect(matches.length).toBe(0);
  });

  test("Boundary 9.4: toggling tags successively returns clean sets", () => {
    let set = new Set<string>();
    set = toggleSetValue(set, "tag1");
    set = toggleSetValue(set, "tag2");
    expect(set.size).toBe(2);

    set = toggleSetValue(set, "tag1");
    expect(set.size).toBe(1);
    expect(set.has("tag2")).toBe(true);
  });

  test("Boundary 9.5: clearing multi-dimensional active filters resets all simultaneously", () => {
    const catalog = [
      VOICE_MODEL_FIXTURES.chineseSenseVoice,
      VOICE_MODEL_FIXTURES.englishParakeet,
      VOICE_MODEL_FIXTURES.whisperMedium,
    ] as any[];

    // 1. Setup multi-dimensional active filters
    const activeFilters = {
      ...createVoiceModelFilterState(),
      searchQuery: "sense",
      statusFilter: "downloaded" as const,
      languageFilter: new Set(["zh"]),
      typeFilter: new Set(["sensevoice"]),
    };

    const filtered = applyVoiceModelFilters(catalog, activeFilters);
    expect(filtered.length).toBeLessThan(catalog.length);

    // 2. Clear / reset filters via contract function
    const resetFilters = resetVoiceModelFilters(activeFilters);
    const restored = applyVoiceModelFilters(catalog, resetFilters);

    // 3. Verify all filter dimensions reset and full catalog is restored
    expect(restored.length).toBe(catalog.length);
    expect(resetFilters.searchQuery).toBe("");
    expect(resetFilters.statusFilter).toBe("all");
    expect(resetFilters.languageFilter.size).toBe(0);
    expect(resetFilters.typeFilter.size).toBe(0);
    expect(resetFilters.showGranularDrawer).toBe(false);
  });
});
