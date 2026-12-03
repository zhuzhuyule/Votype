import { describe, expect, test } from "bun:test";
import {
  ALL_LANGUAGE_KEYS,
  TYPE_KEYS,
} from "../../../src/components/settings/asr-models/constants";
import { toggleSetValue } from "../../../src/components/settings/asr-models/utils";
import {
  createVoiceModelFilterState,
  applyVoiceModelFilters,
  resetVoiceModelFilters,
} from "../harness/contractAdapters";

describe("Tier 1 - Feature 09: Voice Model Filter Simplification & Fold", () => {
  test("Feature 9.1: high frequency filters default to status and search query", () => {
    const filters = createVoiceModelFilterState();
    expect(filters.statusFilter).toBe("all");
    expect(filters.searchQuery).toBe("");
    expect(filters.showGranularDrawer).toBe(false);
  });

  test("Feature 9.2: filtering by search query matches title and model ID accurately", () => {
    const sampleModels = [
      { id: "whisper-medium", name: "Whisper Medium" },
      { id: "sensevoice-small", name: "SenseVoice Small" },
      { id: "parakeet-unified", name: "Parakeet 0.6B" },
    ];

    const filters = {
      ...createVoiceModelFilterState(),
      searchQuery: "sense",
    };
    const filtered = applyVoiceModelFilters(sampleModels, filters);
    expect(filtered.length).toBe(1);
    expect(filtered[0].id).toBe("sensevoice-small");
  });

  test("Feature 9.3: filtering by status (downloaded / recommended) isolates relevant subset", () => {
    const sampleModels = [
      { id: "m1", downloaded: true, recommended: false },
      { id: "m2", downloaded: false, recommended: true },
      { id: "m3", downloaded: false, recommended: false },
    ];

    const downloadedOnly = applyVoiceModelFilters(sampleModels, {
      ...createVoiceModelFilterState(),
      statusFilter: "downloaded",
    });
    const recommendedOnly = applyVoiceModelFilters(sampleModels, {
      ...createVoiceModelFilterState(),
      statusFilter: "recommended",
    });

    expect(downloadedOnly.length).toBe(1);
    expect(downloadedOnly[0].id).toBe("m1");
    expect(recommendedOnly.length).toBe(1);
    expect(recommendedOnly[0].id).toBe("m2");
  });

  test("Feature 9.4: granular language and model architecture tags are folded by default", () => {
    const filters = createVoiceModelFilterState();
    expect(filters.showGranularDrawer).toBe(false);
    expect(ALL_LANGUAGE_KEYS.length).toBeGreaterThanOrEqual(10);
    expect(TYPE_KEYS.length).toBeGreaterThanOrEqual(5);
  });

  test("Feature 9.5: resetting filters restores all dimensions to initial defaults", () => {
    const filters = createVoiceModelFilterState();
    filters.searchQuery = "custom query";
    filters.statusFilter = "downloaded";
    filters.languageFilter.add("zh");
    filters.typeFilter.add("whisper");
    filters.showGranularDrawer = true;

    // Reset via contract adapter
    const resetFilters = resetVoiceModelFilters(filters);
    expect(resetFilters.searchQuery).toBe("");
    expect(resetFilters.statusFilter).toBe("all");
    expect(resetFilters.languageFilter.size).toBe(0);
    expect(resetFilters.typeFilter.size).toBe(0);
    expect(resetFilters.showGranularDrawer).toBe(false);
  });

  test("Feature 9.6: toggling a filter tag adds or removes it from active set", () => {
    let tags = new Set<string>();
    tags = toggleSetValue(tags, "zh");
    expect(tags.has("zh")).toBe(true);

    tags = toggleSetValue(tags, "zh");
    expect(tags.has("zh")).toBe(false);
  });
});
