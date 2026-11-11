import { describe, expect, test } from "bun:test";
import type { ModelInfo } from "../src/lib/types";
import {
  getModelScorePercentages,
  getScoreBadgeColor,
  parseLanguageKeys,
} from "../src/components/settings/asr-models/utils";

const makeModel = (overrides: Partial<ModelInfo> = {}): ModelInfo => ({
  id: "custom-model",
  name: "Custom Model",
  description: "",
  filename: "model.gguf",
  url: null,
  size_mb: 100,
  is_downloaded: false,
  is_downloading: false,
  partial_size: 0,
  is_directory: false,
  engine_type: "TranscribeCpp",
  accuracy_score: 0,
  speed_score: 0,
  supports_translation: false,
  is_recommended: false,
  supported_languages: [],
  supports_language_detection: false,
  is_custom: false,
  is_default: true,
  supports_streaming: false,
  ...overrides,
});

describe("asr-models utils", () => {
  test("parseLanguageKeys prioritizes schema v2 supported_languages", () => {
    const model = makeModel({
      id: "opaque-catalog-id",
      supported_languages: ["cmn", "zh-Hans", "en-US", "yue"],
    });
    expect(parseLanguageKeys(model)).toEqual([
      "multilingual",
      "zh",
      "en",
      "yue",
    ]);
  });

  test("parseLanguageKeys maps single supported language without multilingual", () => {
    const model = makeModel({
      id: "parakeet-unified-en-0.6b",
      supported_languages: ["en"],
    });
    expect(parseLanguageKeys(model)).toEqual(["en"]);
  });

  test("parseLanguageKeys falls back to tags and ID when supported_languages is empty", () => {
    const tagged = makeModel({
      id: "custom-url",
      tags: ["ja", "en"],
    });
    expect(parseLanguageKeys(tagged)).toEqual(["ja", "en"]);

    const byId = makeModel({
      id: "my-cantonese-zh-model",
    });
    expect(parseLanguageKeys(byId)).toEqual(["multilingual", "yue", "zh"]);
  });

  test("getModelScorePercentages ignores unmeasured defaults and rounds real scores", () => {
    expect(
      getModelScorePercentages(
        makeModel({ accuracy_score: 0, speed_score: 0.1 }),
      ),
    ).toEqual({ accuracy: null, speed: null });

    expect(
      getModelScorePercentages(
        makeModel({ accuracy_score: 0.874, speed_score: 0.926 }),
      ),
    ).toEqual({ accuracy: 87, speed: 93 });
  });

  test("getScoreBadgeColor maps score thresholds consistently", () => {
    expect(getScoreBadgeColor(0.85)).toBe("green");
    expect(getScoreBadgeColor(0.7)).toBe("blue");
    expect(getScoreBadgeColor(0.4)).toBe("amber");
  });
});
