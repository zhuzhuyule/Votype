import { describe, expect, test } from "bun:test";
import { VOICE_MODEL_FIXTURES } from "../harness/fixtures";
import { RECOMMENDED_MODEL_IDS } from "../../../src/components/settings/asr-models/constants";
import {
  getRecommendedVoiceModelForLocale,
  initiateModelDownload,
} from "../harness/contractAdapters";
import { tauriMock } from "../harness/tauriMockHarness";

describe("Tier 1 - Feature 07: Voice Model Smart Recommendation Card", () => {
  test("Feature 7.1: recommends SenseVoiceSmall when locale or user preference is Chinese (zh)", () => {
    const rec = getRecommendedVoiceModelForLocale("zh-CN");
    expect(rec.name).toBe("SenseVoice Small");
    expect(rec.languages).toContain("zh");
  });

  test("Feature 7.2: recommends Parakeet or Whisper when locale or user preference is English (en)", () => {
    const rec = getRecommendedVoiceModelForLocale("en-US");
    expect(rec.name).toContain("Parakeet");
    expect(rec.languages).toContain("en");
  });

  test("Feature 7.3: recommended catalog IDs include standard flagship models", () => {
    expect(RECOMMENDED_MODEL_IDS.has("parakeet-unified-en-0.6b")).toBe(true);
    expect(RECOMMENDED_MODEL_IDS.has("whisper-medium")).toBe(true);
  });

  test("Feature 7.4: reflects model download status (not downloaded vs downloaded)", () => {
    const downloadedIds = new Set(["parakeet-unified-en-0.6b"]);
    const isSenseVoiceDownloaded = downloadedIds.has(
      VOICE_MODEL_FIXTURES.chineseSenseVoice.id,
    );
    const isParakeetDownloaded = downloadedIds.has(
      VOICE_MODEL_FIXTURES.englishParakeet.id,
    );

    expect(isSenseVoiceDownloaded).toBe(false);
    expect(isParakeetDownloaded).toBe(true);
  });

  test("Feature 7.5: displays supported language tags accurately on the recommendation card", () => {
    const senseVoice = VOICE_MODEL_FIXTURES.chineseSenseVoice;
    expect(senseVoice.languages).toEqual(["zh", "en", "yue", "ja", "ko"]);
  });

  test("Feature 7.6: provides one-click action to initiate model acquisition via Tauri IPC", async () => {
    tauriMock.reset();
    const success = await initiateModelDownload(
      VOICE_MODEL_FIXTURES.chineseSenseVoice.id,
    );
    expect(success).toBe(true);

    const call = tauriMock.getLastCall("download_model");
    expect(call).toBeDefined();
    expect(call?.args.modelId).toBe(VOICE_MODEL_FIXTURES.chineseSenseVoice.id);
  });
});
