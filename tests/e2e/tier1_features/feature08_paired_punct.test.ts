import { describe, expect, test, beforeEach } from "bun:test";
import { tauriMock } from "../harness/tauriMockHarness";
import {
  resetSettingsStore,
  getSettingsState,
} from "../harness/storeTestHarness";
import { VOICE_MODEL_FIXTURES } from "../harness/fixtures";
import { associatePairedPunctuation } from "../harness/contractAdapters";

describe("Tier 1 - Feature 08: Paired Punctuation Auto-Association", () => {
  beforeEach(() => {
    tauriMock.reset();
    resetSettingsStore({
      punctuation_enabled: false,
      punctuation_model: "punct-zh-en-ct-transformer-2024-04-12-int8",
    });
  });

  test("Feature 8.1: SenseVoice model pairs with sherpa-onnx-online-punct-zh-int8 model", async () => {
    const paired = await associatePairedPunctuation(
      VOICE_MODEL_FIXTURES.chineseSenseVoice.id,
    );
    expect(paired).toBe(
      VOICE_MODEL_FIXTURES.chineseSenseVoice.pairedPunctuationId,
    );
  });

  test("Feature 8.2: auto-associates and enables punctuation_enabled in settings", async () => {
    expect(getSettingsState().settings.punctuation_enabled).toBe(false);
    await associatePairedPunctuation(VOICE_MODEL_FIXTURES.chineseSenseVoice.id);
    expect(getSettingsState().settings.punctuation_enabled).toBe(true);
  });

  test("Feature 8.3: updates punctuation_model setting to paired punctuation model ID", async () => {
    await associatePairedPunctuation(VOICE_MODEL_FIXTURES.chineseSenseVoice.id);
    expect(getSettingsState().settings.punctuation_model).toBe(
      VOICE_MODEL_FIXTURES.chineseSenseVoice.pairedPunctuationId,
    );
  });

  test("Feature 8.4: models with intrinsic punctuation (e.g., Whisper) do not require external punctuation model", async () => {
    const paired = await associatePairedPunctuation(
      VOICE_MODEL_FIXTURES.whisperMedium.id,
    );
    expect(paired).toBeNull();
  });

  test("Feature 8.5: invokes change_punctuation_enabled_setting Tauri IPC command", async () => {
    await associatePairedPunctuation(VOICE_MODEL_FIXTURES.chineseSenseVoice.id);
    const lastCall = tauriMock.getLastCall(
      "change_punctuation_enabled_setting",
    );
    expect(lastCall).toBeDefined();
    expect(lastCall?.args.enabled).toBe(true);
  });

  test("Feature 8.6: invokes change_punctuation_model_setting Tauri IPC command", async () => {
    await associatePairedPunctuation(VOICE_MODEL_FIXTURES.chineseSenseVoice.id);
    const lastCall = tauriMock.getLastCall("change_punctuation_model_setting");
    expect(lastCall).toBeDefined();
    expect(lastCall?.args.model).toBe(
      VOICE_MODEL_FIXTURES.chineseSenseVoice.pairedPunctuationId,
    );
  });
});
