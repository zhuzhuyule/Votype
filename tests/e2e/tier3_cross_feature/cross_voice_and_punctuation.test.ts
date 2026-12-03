import { describe, expect, test, beforeEach } from "bun:test";
import fs from "node:fs";
import path from "node:path";
import {
  getRecommendedVoiceModelForLocale,
  initiateModelDownload,
  associatePairedPunctuation,
  getPairedPunctuationForModel,
  setupRecommendedVoiceModel,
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

describe("Tier 3 - Cross-Feature: Voice Models, Punctuation & Filters (F7, F8, F9, F13)", () => {
  beforeEach(() => {
    resetSettingsStore({
      punctuation_enabled: false,
      punctuation_model: null as any,
    });
    tauriMock.reset();
  });

  test("Cross 2.1: Chinese locale recommendation initiates model download and auto-associates paired punctuation", async () => {
    const rec = getRecommendedVoiceModelForLocale("zh-CN");
    expect(rec).toBeDefined();
    expect(rec.id).toBe(VOICE_MODEL_FIXTURES.chineseSenseVoice.id);

    // 一键联动：触发下载并自动关联配套标点
    const { downloadSuccess, pairedPunctuationId } =
      await setupRecommendedVoiceModel(rec.id);
    expect(downloadSuccess).toBe(true);
    expect(pairedPunctuationId).toBe(VOICE_MODEL_FIXTURES.punctuationInt8.id);

    // 验证 IPC 历史与调用参数
    const downloadCall = tauriMock.getLastCall("download_model");
    expect(downloadCall).toBeDefined();
    expect(downloadCall?.args.modelId).toBe(rec.id);

    const enabledCall = tauriMock.getLastCall(
      "change_punctuation_enabled_setting",
    );
    expect(enabledCall).toBeDefined();
    expect(enabledCall?.args.enabled).toBe(true);

    const modelCall = tauriMock.getLastCall("change_punctuation_model_setting");
    expect(modelCall).toBeDefined();
    expect(modelCall?.args.model).toBe(VOICE_MODEL_FIXTURES.punctuationInt8.id);

    // 验证 store 状态变迁
    const settings = getSettingsState().settings;
    expect(settings.punctuation_enabled).toBe(true);
    expect(settings.punctuation_model).toBe(
      VOICE_MODEL_FIXTURES.punctuationInt8.id,
    );
  });

  test("Cross 2.2: intrinsic punctuation model does not trigger external punctuation association", async () => {
    const whisper = VOICE_MODEL_FIXTURES.whisperMedium;
    const paired = getPairedPunctuationForModel(whisper);
    expect(paired).toBeNull();

    const result = await associatePairedPunctuation(whisper.id);
    expect(result).toBeNull();

    // 验证设置未被意外开启，IPC 未被误触发
    const settings = getSettingsState().settings;
    expect(settings.punctuation_enabled).toBe(false);
    expect(
      tauriMock.getCallsFor("change_punctuation_enabled_setting").length,
    ).toBe(0);
  });

  test("Cross 2.3: filter drawer toggling and search query preserves recommended model visibility", () => {
    const catalog = [
      {
        ...VOICE_MODEL_FIXTURES.chineseSenseVoice,
        is_recommended: true,
        language: "zh",
      },
      {
        ...VOICE_MODEL_FIXTURES.englishParakeet,
        is_recommended: true,
        language: "en",
      },
      {
        ...VOICE_MODEL_FIXTURES.whisperMedium,
        is_recommended: false,
        language: "multilingual",
      },
    ];

    const filterState = createVoiceModelFilterState();
    expect(filterState.showGranularDrawer).toBe(false);

    filterState.statusFilter = "recommended";
    const recommendedOnly = applyVoiceModelFilters(catalog, filterState);
    expect(recommendedOnly.length).toBe(2);

    // 打开细粒度筛选抽屉加入语言限定
    filterState.showGranularDrawer = true;
    filterState.languageFilter.add("zh");
    const zhRecommended = applyVoiceModelFilters(catalog, filterState);
    expect(zhRecommended.length).toBe(1);
    expect(zhRecommended[0].id).toBe(VOICE_MODEL_FIXTURES.chineseSenseVoice.id);

    // 配合模糊搜索框
    filterState.searchQuery = "SenseVoice";
    const searched = applyVoiceModelFilters(catalog, filterState);
    expect(searched.length).toBe(1);
    expect(searched[0].id).toBe(VOICE_MODEL_FIXTURES.chineseSenseVoice.id);

    // 重置全部过滤器回到默认视图
    resetVoiceModelFilters(filterState);
    expect(filterState.searchQuery).toBe("");
    expect(filterState.languageFilter.size).toBe(0);
    expect(filterState.showGranularDrawer).toBe(false);
    expect(applyVoiceModelFilters(catalog, filterState).length).toBe(3);
  });

  test("Cross 2.4: paired punctuation and voice recommendation maintains complete i18n key consistency", () => {
    const zhPath = path.resolve(
      process.cwd(),
      "src/i18n/locales/zh/translation.json",
    );
    const enPath = path.resolve(
      process.cwd(),
      "src/i18n/locales/en/translation.json",
    );
    expect(fs.existsSync(zhPath)).toBe(true);
    expect(fs.existsSync(enPath)).toBe(true);

    const zh = JSON.parse(fs.readFileSync(zhPath, "utf-8"));
    const en = JSON.parse(fs.readFileSync(enPath, "utf-8"));

    expect(zh.settings?.asrModels).toBeDefined();
    expect(en.settings?.asrModels).toBeDefined();
    expect(zh.settings?.asrModels?.filters?.recommended).toBeDefined();
    expect(en.settings?.asrModels?.filters?.recommended).toBeDefined();
    expect(typeof zh.settings.asrModels.filters.recommended).toBe("string");
    expect(typeof en.settings.asrModels.filters.recommended).toBe("string");
    expect(zh.settings.asrModels.filters.recommended.length).toBeGreaterThan(0);
    expect(en.settings.asrModels.filters.recommended.length).toBeGreaterThan(0);
  });
});
