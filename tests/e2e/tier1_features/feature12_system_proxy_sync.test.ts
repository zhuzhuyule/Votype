import { describe, expect, test, beforeEach } from "bun:test";
import { invoke } from "@tauri-apps/api/core";
import { tauriMock } from "../harness/tauriMockHarness";
import {
  resetSettingsStore,
  getSettingsState,
} from "../harness/storeTestHarness";
import { syncSystemProxyToSettings } from "../harness/contractAdapters";

describe("Tier 1 - Feature 12: System Proxy Read & Sync", () => {
  beforeEach(() => {
    tauriMock.reset();
    resetSettingsStore({
      proxy_url: null,
      proxy_global_enabled: false,
    });
  });

  test("Feature 12.1: calls get_system_proxy Tauri command via IPC", async () => {
    tauriMock.setSystemProxy("http://127.0.0.1:7890");
    const result = await invoke<string | null>("get_system_proxy");

    expect(result).toBe("http://127.0.0.1:7890");
    const call = tauriMock.getLastCall("get_system_proxy");
    expect(call).toBeDefined();
  });

  test("Feature 12.2: receives system HTTP proxy and updates proxy settings", async () => {
    tauriMock.setSystemProxy("http://127.0.0.1:7890");
    const synced = await syncSystemProxyToSettings();

    expect(synced).toBe("http://127.0.0.1:7890");
    expect(getSettingsState().settings.proxy_url).toBe("http://127.0.0.1:7890");
    expect(getSettingsState().settings.proxy_global_enabled).toBe(true);
  });

  test("Feature 12.3: receives system SOCKS5 proxy and preserves socks protocol", async () => {
    tauriMock.setSystemProxy("socks5://127.0.0.1:1080");
    const synced = await syncSystemProxyToSettings();

    expect(synced).toBe("socks5://127.0.0.1:1080");
    expect(getSettingsState().settings.proxy_url).toContain("socks5://");
  });

  test("Feature 12.4: dispatches set_proxy_settings IPC when user synchronizes system proxy", async () => {
    tauriMock.setSystemProxy("http://127.0.0.1:7890");
    await syncSystemProxyToSettings();

    const call = tauriMock.getLastCall("set_proxy_settings");
    expect(call).toBeDefined();
    expect(call?.args.url).toBe("http://127.0.0.1:7890");
    expect(call?.args.global_enabled).toBe(true);
  });

  test("Feature 12.5: handles system proxy returned as null without throwing or overwriting with empty", async () => {
    resetSettingsStore({
      proxy_url: "http://existing.proxy:8080",
      proxy_global_enabled: true,
    });
    tauriMock.setSystemProxy(null);

    const synced = await syncSystemProxyToSettings();
    expect(synced).toBeNull();
    // Existing proxy is not overwritten when system proxy is not active
    expect(getSettingsState().settings.proxy_url).toBe(
      "http://existing.proxy:8080",
    );
  });

  test("Feature 12.6: updates Zustand settings.proxy_url upon successful synchronization", async () => {
    tauriMock.setSystemProxy("http://10.0.0.5:8888");
    await syncSystemProxyToSettings();

    expect(getSettingsState().settings.proxy_url).toBe("http://10.0.0.5:8888");
  });
});
