import { describe, expect, test, beforeEach } from "bun:test";
import {
  generateProfilesFromPresets,
  createPromptEditorState,
  toggleAdvancedSettings,
  updatePromptEditorParameters,
  clampPromptParameters,
  parseProxyUrl,
  buildProxyUrl,
  safeSyncSystemProxy,
} from "../harness/contractAdapters";
import {
  resetSettingsStore,
  getSettingsState,
} from "../harness/storeTestHarness";
import { tauriMock } from "../harness/tauriMockHarness";

describe("Tier 4 - User Journey: Power User Rules & Proxy (F10, F11, F12, F4, F5)", () => {
  beforeEach(() => {
    resetSettingsStore({
      proxy_url: null,
      proxy_global_enabled: false,
      app_review_policies: [],
    });
    tauriMock.reset();
  });

  test("Journey 3.1: generates preset application rules enforcing terminal never-polish constraints", () => {
    // 首次生成预设规则
    const { newProfiles, addedCount } = generateProfilesFromPresets(
      [],
      ["CodeEditor", "Terminal", "InstantMessaging", "Notes"],
    );

    expect(addedCount).toBeGreaterThan(0);
    expect(newProfiles.length).toBe(addedCount);

    // 终端规则必须强制为 policy: "never" 且 prompt_id: "__SKIP_POST_PROCESS__"
    const terminalProfiles = newProfiles.filter((p) => {
      const name = (p.name || p.app_name || "").toLowerCase();
      return (
        name.includes("terminal") ||
        name.includes("iterm") ||
        name.includes("warp")
      );
    });
    expect(terminalProfiles.length).toBeGreaterThan(0);
    for (const term of terminalProfiles) {
      expect(term.policy).toBe("never");
      expect(term.prompt_id).toBe("__SKIP_POST_PROCESS__");
    }

    // 代码编辑器规则必须默认为 "always"
    const editorProfiles = newProfiles.filter((p) => {
      const name = (p.name || p.app_name || "").toLowerCase();
      return (
        name.includes("code") ||
        name.includes("cursor") ||
        name.includes("intellij")
      );
    });
    expect(editorProfiles.length).toBeGreaterThan(0);
    for (const editor of editorProfiles) {
      expect(editor.policy).toBe("always");
    }

    // 幂等性校验：再次全量执行生成，新增条数必定为 0
    const secondRun = generateProfilesFromPresets(newProfiles, ["all"]);
    expect(secondRun.addedCount).toBe(0);
    expect(secondRun.newProfiles.length).toBe(newProfiles.length);
  });

  test("Journey 3.2: toggles parameter folding, clamps out-of-bounds parameters, and respects lock protection", () => {
    let state = createPromptEditorState({ showAdvanced: false });
    expect(state.showAdvanced).toBe(false);

    // 步骤 1：展开高级设置抽屉
    state = toggleAdvancedSettings(state);
    expect(state.showAdvanced).toBe(true);

    // 步骤 2：输入越界极端数值，自动触发防御性钳制
    const updateRes = updatePromptEditorParameters(state, {
      temperature: 3.8, // 越界上限，应钳制为 2.0
      top_p: -0.5, // 越界下限，应钳制为 0.0
      presence_penalty: 5.0, // 越界上限，应钳制为 2.0
      max_tokens: -100, // 非正整数，应置为 null
    });
    expect(updateRes.success).toBe(true);
    state = updateRes.state;

    expect(state.temperature).toBe(2.0);
    expect(state.top_p).toBe(0.0);
    expect(state.presence_penalty).toBe(2.0);
    expect(state.max_tokens).toBeNull();

    // 步骤 3：锁定提示词保护，拒绝任何参数篡改
    state.locked = true;
    const lockedUpdate = updatePromptEditorParameters(state, {
      temperature: 0.5,
    });
    expect(lockedUpdate.success).toBe(false);
    expect(lockedUpdate.state.temperature).toBe(2.0);
  });

  test("Journey 3.3: parses complex proxy URL with credentials and synchronizes macOS system proxy via IPC", async () => {
    // 步骤 1：复杂代理整串 URL 粘贴解析与标准规范化
    const complexRawProxy =
      "http://zac_dev:p%40ss%23456@proxy.corp.internal:8080";
    const parsed = parseProxyUrl(complexRawProxy);
    expect(parsed).not.toBeNull();
    expect(parsed!.protocol).toBe("http");
    expect(parsed!.username).toBe("zac_dev");
    expect(parsed!.password).toBe("p@ss#456");
    expect(parsed!.host).toBe("proxy.corp.internal");
    expect(parsed!.port).toBe("8080");

    const rebuilt = buildProxyUrl(parsed!);
    expect(rebuilt).toContain("proxy.corp.internal:8080");
    expect(rebuilt).toContain("zac_dev");

    // 步骤 2：一键读取系统代理并同步至 SettingsStore 与 Tauri IPC
    tauriMock.setSystemProxy("socks5://127.0.0.1:1080");

    const syncResult = await safeSyncSystemProxy();
    expect(syncResult.success).toBe(true);
    expect(syncResult.url).toBe("socks5://127.0.0.1:1080");

    // 校验 Store 状态同步
    const settings = getSettingsState().settings;
    expect(settings.proxy_url).toBe("socks5://127.0.0.1:1080");
    expect(settings.proxy_global_enabled).toBe(true);

    // 校验 Tauri IPC 派发
    const lastIpc = tauriMock.getLastCall("set_proxy_settings");
    expect(lastIpc).toBeDefined();
    expect(lastIpc?.args.url).toBe("socks5://127.0.0.1:1080");
    expect(lastIpc?.args.global_enabled).toBe(true);
  });
});
