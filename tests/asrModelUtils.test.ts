import { describe, expect, test } from "bun:test";
import type { ModelInfo } from "../src/lib/types";
import {
  getModelScorePercentages,
  getScoreBadgeColor,
  parseLanguageKeys,
  getPairedPunctuationModelId,
  getPairedPunctuationForModel,
  getRecommendedVoiceModelForLocale,
} from "../src/components/settings/asr-models/utils";
import { RECOMMENDED_COMBO_PUNCT_ID } from "../src/components/settings/asr-models/constants";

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

  test("getPairedPunctuationModelId maps SenseVoice models and ignores punctuation/others", () => {
    expect(getPairedPunctuationModelId("SenseVoiceSmall")).toBe(
      RECOMMENDED_COMBO_PUNCT_ID,
    );
    expect(
      getPairedPunctuationModelId(
        "sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17",
      ),
    ).toBe(RECOMMENDED_COMBO_PUNCT_ID);
    expect(
      getPairedPunctuationModelId("punct-zh-en-ct-transformer"),
    ).toBeNull();
    expect(getPairedPunctuationModelId("whisper-medium")).toBeNull();
    expect(getPairedPunctuationModelId("")).toBeNull();
  });

  test("getPairedPunctuationForModel respects intrinsic punctuation and explicit paired ID", () => {
    expect(
      getPairedPunctuationForModel({
        id: "SenseVoiceSmall",
        hasIntrinsicPunctuation: true,
      }),
    ).toBeNull();
    expect(
      getPairedPunctuationForModel({
        id: "custom-model",
        pairedPunctuationId: "custom-punct",
      }),
    ).toBe("custom-punct");
    expect(
      getPairedPunctuationForModel({
        id: "SenseVoiceSmall",
      }),
    ).toBe(RECOMMENDED_COMBO_PUNCT_ID);
    expect(getPairedPunctuationForModel(null)).toBeNull();
  });

  test("getRecommendedVoiceModelForLocale resolves language matches and fallbacks", () => {
    const catalog = [
      makeModel({ id: "SenseVoiceSmall", name: "SenseVoice Small" }),
      makeModel({ id: "parakeet-unified-en", name: "Parakeet 0.6B" }),
      makeModel({ id: "whisper-medium", name: "Whisper Medium" }),
    ];

    expect(getRecommendedVoiceModelForLocale("zh-CN", catalog)?.id).toBe(
      "SenseVoiceSmall",
    );
    expect(getRecommendedVoiceModelForLocale("yue-HK", catalog)?.id).toBe(
      "SenseVoiceSmall",
    );
    expect(getRecommendedVoiceModelForLocale("en-US", catalog)?.id).toBe(
      "parakeet-unified-en",
    );
    expect(getRecommendedVoiceModelForLocale("de-DE", catalog)?.id).toBe(
      "whisper-medium",
    );
    expect(getRecommendedVoiceModelForLocale(null, catalog)?.id).toBe(
      "whisper-medium",
    );
    expect(getRecommendedVoiceModelForLocale("zh-CN", [])).toBeNull();
  });
});
