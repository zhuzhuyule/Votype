/**
 * Tauri IPC Mock Harness for E2E Tests
 * Uses @tauri-apps/api/mocks to intercept, record, and inspect all Tauri IPC calls.
 */

import { mockIPC, clearMocks } from "@tauri-apps/api/mocks";

// Ensure globalThis.window exists for headless Bun environment
if (typeof window === "undefined") {
  globalThis.window = globalThis as unknown as Window & typeof globalThis;
}
if (!globalThis.window.addEventListener) {
  globalThis.window.addEventListener = () => {};
}
if (!globalThis.window.removeEventListener) {
  globalThis.window.removeEventListener = () => {};
}

export interface IpcCallRecord {
  cmd: string;
  args: any;
  timestamp: number;
}

export interface InferenceResultFixture {
  content?: string | null;
  reasoning_content?: string | null;
  duration_ms?: number | null;
  total_tokens?: number | null;
}

const INITIAL_MOCK_SETTINGS_STATE = {
  cached_models: [],
  selected_prompt_model: null,
  length_routing_short_model: null,
  length_routing_long_model: null,
  post_process_intent_model: null,
  length_routing_enabled: false,
  post_process_enabled: false,
  punctuation_enabled: false,
  punctuation_model: "punct-zh-en-ct-transformer-2024-04-12-int8",
  proxy_url: null,
  proxy_global_enabled: false,
};

class TauriMockController {
  private calls: IpcCallRecord[] = [];
  private systemProxy: string | null = "http://127.0.0.1:7890";
  private systemProxyError: Error | null = null;
  private promptRunResult: InferenceResultFixture = {
    content: "这是经大模型润色优化后的文本样例，语言流畅简明。",
    reasoning_content: null,
    duration_ms: 185,
    total_tokens: 38,
  };
  private promptRunError: Error | null = null;
  private customHandlers: Map<string, (args: any) => any> = new Map();
  private mockSettingsState: any = JSON.parse(
    JSON.stringify(INITIAL_MOCK_SETTINGS_STATE),
  );
  private initialized = false;

  public init() {
    if (this.initialized) return;
    this.initialized = true;

    mockIPC((cmd: string, args: any) => {
      this.calls.push({
        cmd,
        args,
        timestamp: Date.now(),
      });

      // Custom handler override
      if (this.customHandlers.has(cmd)) {
        return this.customHandlers.get(cmd)!(args);
      }

      // Built-in command handling
      switch (cmd) {
        case "get_system_proxy":
          if (this.systemProxyError) {
            throw this.systemProxyError;
          }
          return this.systemProxy;

        case "test_post_process_prompt_run":
          if (this.promptRunError) {
            throw this.promptRunError;
          }
          return this.promptRunResult;

        case "test_proxy_connection":
          return { success: true };

        case "set_proxy_settings":
          if (args) {
            this.mockSettingsState.proxy_url = args.url;
            this.mockSettingsState.proxy_global_enabled = args.global_enabled;
          }
          return null;

        case "set_provider_use_proxy":
          return null;

        case "change_punctuation_enabled_setting":
          if (args) {
            this.mockSettingsState.punctuation_enabled = args.enabled;
          }
          return null;

        case "change_punctuation_model_setting":
          if (args) {
            this.mockSettingsState.punctuation_model = args.model;
          }
          return null;

        case "add_cached_model":
          if (args?.model) {
            if (!this.mockSettingsState.cached_models) {
              this.mockSettingsState.cached_models = [];
            }
            if (
              !this.mockSettingsState.cached_models.some(
                (m: any) => m.id === args.model.id,
              )
            ) {
              this.mockSettingsState.cached_models.push(args.model);
            }
          }
          return null;

        case "update_model_chain":
          if (args?.field) {
            this.mockSettingsState[args.field] = args.chain;
          }
          return null;

        case "change_length_routing_enabled_setting":
          if (args) {
            this.mockSettingsState.length_routing_enabled = args.enabled;
          }
          return null;

        case "change_post_process_enabled_setting":
          if (args) {
            this.mockSettingsState.post_process_enabled = args.enabled;
          }
          return null;

        case "set_post_process_provider":
          return null;

        case "get_app_settings":
        case "get_settings":
        case "get_default_settings":
          return { ...this.mockSettingsState };

        case "write_settings":
        case "save_settings":
          if (args?.settings) {
            this.mockSettingsState = {
              ...this.mockSettingsState,
              ...args.settings,
            };
          }
          return null;

        default:
          return null;
      }
    });
  }

  public registerHandler(cmd: string, handler: (args: any) => any) {
    this.customHandlers.set(cmd, handler);
  }

  public removeHandler(cmd: string) {
    this.customHandlers.delete(cmd);
  }

  public setSystemProxy(value: string | null) {
    this.systemProxy = value;
    this.systemProxyError = null;
  }

  public setSystemProxyError(err: Error | null) {
    this.systemProxyError = err;
  }

  public setPromptRunResult(result: InferenceResultFixture) {
    this.promptRunResult = result;
    this.promptRunError = null;
  }

  public setPromptRunError(err: Error | null) {
    this.promptRunError = err;
  }

  public syncSettings(settings: any) {
    this.mockSettingsState = {
      ...this.mockSettingsState,
      ...settings,
    };
  }

  public getCalls(): IpcCallRecord[] {
    return [...this.calls];
  }

  public getCallsFor(cmd: string): IpcCallRecord[] {
    return this.calls.filter((c) => c.cmd === cmd);
  }

  public getLastCall(cmd?: string): IpcCallRecord | undefined {
    if (!cmd) return this.calls[this.calls.length - 1];
    const filtered = this.getCallsFor(cmd);
    return filtered[filtered.length - 1];
  }

  public clearHistory() {
    this.calls = [];
  }

  public reset() {
    this.calls = [];
    this.systemProxy = "http://127.0.0.1:7890";
    this.systemProxyError = null;
    this.promptRunResult = {
      content: "这是经大模型润色优化后的文本样例，语言流畅简明。",
      reasoning_content: null,
      duration_ms: 185,
      total_tokens: 38,
    };
    this.promptRunError = null;
    this.customHandlers.clear();
    this.mockSettingsState = JSON.parse(
      JSON.stringify(INITIAL_MOCK_SETTINGS_STATE),
    );
  }

  public teardown() {
    clearMocks();
    this.reset();
    this.initialized = false;
  }
}

export const tauriMock = new TauriMockController();
tauriMock.init();
