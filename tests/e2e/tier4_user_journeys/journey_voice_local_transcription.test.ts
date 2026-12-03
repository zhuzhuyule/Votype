import { describe, expect, test, beforeEach } from "bun:test";
import {
  getRecommendedVoiceModelForLocale,
  setupRecommendedVoiceModel,
  associatePairedPunctuation,
  getPairedPunctuationForModel,
  createVoiceModelFilterState,
  applyVoiceModelFilters,
  resetVoiceModelFilters,
} from "../harness/contractAdapters";
import {
  resetSettingsStore,
  getSettingsState,
} from "../harness/storeTestHarness";
import { tauriMock } from "../harness/tauriMockHarness";
import { VOICE_MODEL_FIXTURES } from "../harness/fixtures";

describe("Tier 4 - User Journey: Voice Local Transcription & Punctuation (F7, F8, F9, F13)", () => {
  beforeEach(() => {
    resetSettingsStore({
      punctuation_enabled: false,
      punctuation_model: null as any,
    });
    tauriMock.reset();
  });

  test("Journey 2.1: detects Chinese locale and renders SenseVoice smart recommendation card", () => {
    const recommendedModel = getRecommendedVoiceModelForLocale("zh-CN");
    expect(recommendedModel).toBeDefined();
    expect(recommendedModel.id).toBe(VOICE_MODEL_FIXTURES.chineseSenseVoice.id);
    expect(recommendedModel.languages).toContain("zh");
    expect(recommendedModel.isRecommendedZh).toBe(true);
    expect(recommendedModel.pairedPunctuationId).toBe(
      VOICE_MODEL_FIXTURES.punctuationInt8.id,
    );
  });

  test("Journey 2.2: downloads recommended SenseVoice and automatically enables paired punctuation model", async () => {
    const senseVoiceId = VOICE_MODEL_FIXTURES.chineseSenseVoice.id;

    // 用户在推荐卡片点击“一键获取”
    const { downloadSuccess, pairedPunctuationId } =
      await setupRecommendedVoiceModel(senseVoiceId);

    expect(downloadSuccess).toBe(true);
    expect(pairedPunctuationId).toBe(VOICE_MODEL_FIXTURES.punctuationInt8.id);

    // 审计底层 Tauri IPC 交互
    const downloadCall = tauriMock.getLastCall("download_model");
    expect(downloadCall).toBeDefined();
    expect(downloadCall?.args.modelId).toBe(senseVoiceId);

    const punctEnabledCall = tauriMock.getLastCall(
      "change_punctuation_enabled_setting",
    );
    expect(punctEnabledCall).toBeDefined();
    expect(punctEnabledCall?.args.enabled).toBe(true);

    const punctModelCall = tauriMock.getLastCall(
      "change_punctuation_model_setting",
    );
    expect(punctModelCall).toBeDefined();
    expect(punctModelCall?.args.model).toBe(
      VOICE_MODEL_FIXTURES.punctuationInt8.id,
    );

    // 校验 Store 响应式状态变迁
    const settings = getSettingsState().settings;
    expect(settings.punctuation_enabled).toBe(true);
    expect(settings.punctuation_model).toBe(
      VOICE_MODEL_FIXTURES.punctuationInt8.id,
    );
  });

  test("Journey 2.3: preserves clean state without external punctuation for models with intrinsic punctuation", async () => {
    const whisper = VOICE_MODEL_FIXTURES.whisperMedium;
    const paired = getPairedPunctuationForModel(whisper);
    expect(paired).toBeNull();

    const result = await associatePairedPunctuation(whisper.id);
    expect(result).toBeNull();

    // 校验外部标点未被意外激活
    const settings = getSettingsState().settings;
    expect(settings.punctuation_enabled).toBe(false);
    expect(
      tauriMock.getCallsFor("change_punctuation_enabled_setting").length,
    ).toBe(0);
  });

  test("Journey 2.4: operates streamlined filter bar, drawer expansion and full reset cycle", () => {
    const fullCatalog = [
      {
        ...VOICE_MODEL_FIXTURES.chineseSenseVoice,
        is_recommended: true,
        language: "zh",
        downloaded: true,
      },
      {
        ...VOICE_MODEL_FIXTURES.englishParakeet,
        is_recommended: true,
        language: "en",
        downloaded: false,
      },
      {
        ...VOICE_MODEL_FIXTURES.whisperMedium,
        is_recommended: false,
        language: "multilingual",
        downloaded: true,
      },
      {
        ...VOICE_MODEL_FIXTURES.punctuationInt8,
        is_recommended: false,
        language: "zh",
        downloaded: true,
      },
    ];

    const filterState = createVoiceModelFilterState();
    expect(filterState.showGranularDrawer).toBe(false);
    expect(filterState.statusFilter).toBe("all");

    // 步骤 1：单行高频搜索
    filterState.searchQuery = "sense";
    const searchResult = applyVoiceModelFilters(fullCatalog, filterState);
    expect(searchResult.length).toBe(1);
    expect(searchResult[0].id).toBe(VOICE_MODEL_FIXTURES.chineseSenseVoice.id);

    // 步骤 2：打开抽屉展开细粒度多维组合筛选
    filterState.searchQuery = "";
    filterState.showGranularDrawer = true;
    filterState.statusFilter = "downloaded";
    filterState.languageFilter.add("zh");

    const drawerResult = applyVoiceModelFilters(fullCatalog, filterState);
    expect(drawerResult.length).toBe(3);
    expect(
      drawerResult.some(
        (m) => m.id === VOICE_MODEL_FIXTURES.chineseSenseVoice.id,
      ),
    ).toBe(true);
    expect(
      drawerResult.some((m) => m.id === VOICE_MODEL_FIXTURES.whisperMedium.id),
    ).toBe(true);
    expect(
      drawerResult.some(
        (m) => m.id === VOICE_MODEL_FIXTURES.englishParakeet.id,
      ),
    ).toBe(false);

    // 步骤 3：一键重置筛选器，恢复精简默认视图
    resetVoiceModelFilters(filterState);
    expect(filterState.searchQuery).toBe("");
    expect(filterState.showGranularDrawer).toBe(false);
    expect(filterState.statusFilter).toBe("all");
    expect(filterState.languageFilter.size).toBe(0);

    const resetResult = applyVoiceModelFilters(fullCatalog, filterState);
    expect(resetResult.length).toBe(4);
  });
});
