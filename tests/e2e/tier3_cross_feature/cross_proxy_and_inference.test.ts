import { describe, expect, test, beforeEach } from "bun:test";
import { invoke } from "@tauri-apps/api/core";
import {
  parseProxyUrl,
  buildProxyUrl,
  safeSyncSystemProxy,
  executePromptPreview,
} from "../harness/contractAdapters";
import {
  resetSettingsStore,
  getSettingsState,
} from "../harness/storeTestHarness";
import { tauriMock } from "../harness/tauriMockHarness";
import { PROXY_FIXTURES } from "../harness/fixtures";

describe("Tier 3 - Cross-Feature: Proxy Synchronization & LLM Inference (F11, F12, F1, F4)", () => {
  beforeEach(() => {
    resetSettingsStore({
      proxy_url: null,
      proxy_global_enabled: false,
    });
    tauriMock.reset();
  });

  test("Cross 3.1: reads raw system proxy, normalizes via URL parser, and synchronizes to store & IPC", async () => {
    tauriMock.setSystemProxy("127.0.0.1:7890");

    const syncResult = await safeSyncSystemProxy();
    expect(syncResult.success).toBe(true);
    expect(syncResult.url).toBe("http://127.0.0.1:7890");

    const settings = getSettingsState().settings;
    expect(settings.proxy_url).toBe("http://127.0.0.1:7890");
    expect(settings.proxy_global_enabled).toBe(true);

    const lastIpc = tauriMock.getLastCall("set_proxy_settings");
    expect(lastIpc).toBeDefined();
    expect(lastIpc?.args.url).toBe("http://127.0.0.1:7890");
    expect(lastIpc?.args.global_enabled).toBe(true);
  });

  test("Cross 3.2: preserves SOCKS5 protocol scheme without auto-downgrading during system proxy sync", async () => {
    tauriMock.setSystemProxy("socks5://127.0.0.1:1080");

    const syncResult = await safeSyncSystemProxy();
    expect(syncResult.success).toBe(true);
    expect(syncResult.url).toBe("socks5://127.0.0.1:1080");

    const settings = getSettingsState().settings;
    expect(settings.proxy_url).toBe("socks5://127.0.0.1:1080");

    const testRes = await invoke<any>("test_proxy_connection");
    expect(testRes.success).toBe(true);
  });

  test("Cross 3.3: configured proxy environment precedes prompt preview test run in IPC audit", async () => {
    // 步骤 1：同步网络代理
    tauriMock.setSystemProxy(PROXY_FIXTURES.withAuth.raw);
    const syncResult = await safeSyncSystemProxy();
    expect(syncResult.success).toBe(true);

    // 步骤 2：执行提示词试跑
    tauriMock.setPromptRunResult({
      content: "经代理穿透的改写响应",
      duration_ms: 310,
      total_tokens: 45,
    });

    const res = await executePromptPreview({
      inputText: "测试代理环境下的提示词",
      instructions: "精简表达",
      modelId: "gpt-4o",
      providerId: "openai",
    });

    expect(res.content).toBe("经代理穿透的改写响应");
    expect(res.duration_ms).toBe(310);

    // 步骤 3：严格审计 IPC 调用时序
    const calls = tauriMock.getCalls();
    const setProxyIdx = calls.findIndex((c) => c.cmd === "set_proxy_settings");
    const promptRunIdx = calls.findIndex(
      (c) => c.cmd === "test_post_process_prompt_run",
    );
    expect(setProxyIdx).toBeGreaterThanOrEqual(0);
    expect(promptRunIdx).toBeGreaterThan(setProxyIdx);
  });

  test("Cross 3.4: handles system proxy sync failure gracefully and allows manual URL paste fallback", async () => {
    tauriMock.setSystemProxy(null);
    const syncResult = await safeSyncSystemProxy();
    expect(syncResult.success).toBe(false);
    expect(syncResult.reason).toBe("no_system_proxy");
    expect(getSettingsState().settings.proxy_url).toBeNull();

    // 容灾回退：用户手动整串粘贴带认证凭证的 URL
    const manualParts = parseProxyUrl(PROXY_FIXTURES.withAuth.raw);
    expect(manualParts).not.toBeNull();
    const rebuilt = buildProxyUrl(manualParts!);
    expect(rebuilt).toContain(PROXY_FIXTURES.withAuth.expected?.host);
    expect(rebuilt).toContain(String(PROXY_FIXTURES.withAuth.expected?.port));

    resetSettingsStore({
      proxy_url: rebuilt,
      proxy_global_enabled: true,
    });
    expect(getSettingsState().settings.proxy_url).toBe(rebuilt);
  });

  test("Cross 3.5: malformed proxy URL string does not corrupt existing valid proxy configuration", () => {
    // 初始已有合法代理
    resetSettingsStore({
      proxy_url: "http://127.0.0.1:7890",
      proxy_global_enabled: true,
    });

    // 尝试解析非法端口或越界格式
    const parsedInvalidPort = parseProxyUrl("http://127.0.0.1:99999");
    expect(parsedInvalidPort).toBeNull();

    const parsedInvalidProtocol = parseProxyUrl("ftp://127.0.0.1:21");
    expect(parsedInvalidProtocol).toBeNull();

    // 验证已有配置完好
    const settings = getSettingsState().settings;
    expect(settings.proxy_url).toBe("http://127.0.0.1:7890");
    expect(settings.proxy_global_enabled).toBe(true);
  });
});
