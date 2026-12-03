import { describe, expect, test, beforeEach } from "bun:test";
import {
  generateProfilesFromPresets,
  createPromptEditorState,
  toggleAdvancedSettings,
  updatePromptEditorParameters,
  clampPromptParameters,
} from "../harness/contractAdapters";
import {
  resetSettingsStore,
  getSettingsState,
} from "../harness/storeTestHarness";
import { tauriMock } from "../harness/tauriMockHarness";
import { PROMPT_STYLE_PRESETS } from "../harness/fixtures";

describe("Tier 3 - Cross-Feature: App Rules, Prompt Styles & Parameter Folding (F10, F3, F5, F13)", () => {
  beforeEach(() => {
    resetSettingsStore({
      app_review_policies: [],
    });
    tauriMock.reset();
  });

  test("Cross 4.1: category presets generate distinct policies and support style prompt binding", () => {
    const { newProfiles, addedCount } = generateProfilesFromPresets([]);
    expect(addedCount).toBeGreaterThan(0);

    // Terminal 规则必须为 never 且带 __SKIP_POST_PROCESS__
    const termProfile = newProfiles.find(
      (p) => p.name === "Terminal" || p.app_name === "Terminal",
    );
    expect(termProfile).toBeDefined();
    expect(termProfile!.policy).toBe("never");
    expect(termProfile!.prompt_id).toBe("__SKIP_POST_PROCESS__");

    // CodeEditor / Notes 规则为 always
    const vsCodeProfile = newProfiles.find((p) =>
      (p.name || p.app_name).includes("Visual Studio Code"),
    );
    expect(vsCodeProfile).toBeDefined();
    expect(vsCodeProfile!.policy).toBe("always");

    // 为 Notes 规则关联 Markdown 风格预设
    const mdPreset = PROMPT_STYLE_PRESETS.find((p) => p.id === "markdown")!;
    expect(mdPreset).toBeDefined();

    const obsidianProfile = newProfiles.find((p) =>
      (p.name || p.app_name).includes("Obsidian"),
    );
    if (obsidianProfile) {
      obsidianProfile.prompt_id = mdPreset.id;
      expect(obsidianProfile.prompt_id).toBe("markdown");
    }
  });

  test("Cross 4.2: toggling prompt styles preserves advanced parameter values across folding state", () => {
    let state = createPromptEditorState({ showAdvanced: false });
    expect(state.showAdvanced).toBe(false);

    // 用户展开并定制高级参数
    state = toggleAdvancedSettings(state);
    expect(state.showAdvanced).toBe(true);

    const updateRes = updatePromptEditorParameters(state, {
      temperature: 0.35,
      top_p: 0.85,
      max_tokens: 1024,
      presence_penalty: 0.2,
    });
    expect(updateRes.success).toBe(true);
    state = updateRes.state;

    // 折叠高级参数面板
    state = toggleAdvancedSettings(state);
    expect(state.showAdvanced).toBe(false);

    // 验证折叠状态下参数未被重置为默认值
    expect(state.temperature).toBe(0.35);
    expect(state.top_p).toBe(0.85);
    expect(state.max_tokens).toBe(1024);
    expect(state.presence_penalty).toBe(0.2);
  });

  test("Cross 4.3: app-specific custom parameters clamp out-of-bounds values defensively", () => {
    const clamped = clampPromptParameters({
      temperature: 3.5,
      top_p: -0.2,
      max_tokens: -50,
      presence_penalty: 4.0,
    });

    expect(clamped.temperature).toBe(2.0); // 上限钳制
    expect(clamped.top_p).toBe(0.0); // 下限钳制
    expect(clamped.max_tokens).toBeNull(); // 非正整数转为 null
    expect(clamped.presence_penalty).toBe(2.0); // 上限钳制
  });

  test("Cross 4.4: selective category generation preserves existing custom rules without overwriting", () => {
    const customUserRule = {
      id: "custom-vscode-1",
      name: "Visual Studio Code",
      app_name: "Visual Studio Code",
      bundle_id: "com.microsoft.VSCode",
      policy: "ask" as const,
      prompt_id: "custom-prompt-abc",
    };

    // 首次仅生成 Terminal 类别
    const step1 = generateProfilesFromPresets([customUserRule], ["Terminal"]);
    expect(
      step1.newProfiles.some((p) =>
        (p.name || p.app_name).includes("Terminal"),
      ),
    ).toBe(true);
    const retained1 = step1.newProfiles.find(
      (p) => p.name === "Visual Studio Code",
    );
    expect(retained1).toBeDefined();
    expect(retained1!.policy).toBe("ask");
    expect(retained1!.prompt_id).toBe("custom-prompt-abc");

    // 随后全量生成，VS Code 依然保留原有定制且不重复添加
    const step2 = generateProfilesFromPresets(step1.newProfiles, ["all"]);
    const vscodeEntries = step2.newProfiles.filter((p) =>
      (p.name || p.app_name).includes("Visual Studio Code"),
    );
    expect(vscodeEntries.length).toBe(1);
    expect(vscodeEntries[0].policy).toBe("ask");
    expect(vscodeEntries[0].prompt_id).toBe("custom-prompt-abc");
  });
});
