import { describe, expect, test, beforeEach } from "bun:test";
import { tauriMock } from "../harness/tauriMockHarness";
import {
  resetSettingsStore,
  getSettingsState,
} from "../harness/storeTestHarness";
import { safeSyncSystemProxy } from "../harness/contractAdapters";

describe("Tier 2 - Boundary: Feature 12 System Proxy Fallback & Error Handling", () => {
  beforeEach(() => {
    tauriMock.reset();
    resetSettingsStore({
      proxy_url: "http://initial.proxy:8080",
      proxy_global_enabled: true,
    });
  });

  test("Boundary 12.1: null system proxy preserves existing settings without crashing", async () => {
    tauriMock.setSystemProxy(null);
    const result = await safeSyncSystemProxy();

    expect(result.success).toBe(false);
    expect(result.reason).toBe("no_system_proxy");
    expect(getSettingsState().settings.proxy_url).toBe(
      "http://initial.proxy:8080",
    );
  });

  test("Boundary 12.2: system proxy command error is caught and settings remain safe", async () => {
    tauriMock.setSystemProxyError(
      new Error("Command failed: scutil --proxy returned error code 1"),
    );
    const result = await safeSyncSystemProxy();

    expect(result.success).toBe(false);
    expect(result.error).toContain("scutil");
    expect(getSettingsState().settings.proxy_url).toBe(
      "http://initial.proxy:8080",
    );
  });

  test("Boundary 12.3: empty or whitespace-only system proxy string treated as no proxy", async () => {
    tauriMock.setSystemProxy("   \n\t  ");
    const result = await safeSyncSystemProxy();

    expect(result.success).toBe(false);
    expect(result.reason).toBe("no_system_proxy");
    expect(getSettingsState().settings.proxy_url).toBe(
      "http://initial.proxy:8080",
    );
  });

  test("Boundary 12.4: system proxy without protocol scheme auto-normalizes to http://", async () => {
    tauriMock.setSystemProxy("192.168.1.1:8080");
    const result = await safeSyncSystemProxy();

    expect(result.success).toBe(true);
    expect(result.url).toBe("http://192.168.1.1:8080");
    expect(getSettingsState().settings.proxy_url).toBe(
      "http://192.168.1.1:8080",
    );
  });

  test("Boundary 12.5: successive identical sync calls are idempotent", async () => {
    tauriMock.setSystemProxy("http://127.0.0.1:7890");
    await safeSyncSystemProxy();
    const callsBefore = tauriMock.getCallsFor("set_proxy_settings").length;

    await safeSyncSystemProxy();
    const callsAfter = tauriMock.getCallsFor("set_proxy_settings").length;

    expect(callsAfter).toBeGreaterThan(callsBefore);
    expect(getSettingsState().settings.proxy_url).toBe("http://127.0.0.1:7890");
  });

  test("Boundary 12.6: synchronizing malformed proxy address rejects update and leaves state unchanged", async () => {
    tauriMock.setSystemProxy("http://127.0.0.1:99999"); // Port out of range
    const result = await safeSyncSystemProxy();

    expect(result.success).toBe(false);
    expect(result.reason).toBe("invalid_proxy_format");
    expect(getSettingsState().settings.proxy_url).toBe(
      "http://initial.proxy:8080",
    );
  });
});
