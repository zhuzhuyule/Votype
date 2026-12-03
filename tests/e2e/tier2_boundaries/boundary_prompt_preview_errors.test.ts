import { describe, expect, test, beforeEach } from "bun:test";
import { invoke } from "@tauri-apps/api/core";
import { tauriMock } from "../harness/tauriMockHarness";
import { PROMPT_STYLE_PRESETS } from "../harness/fixtures";
import {
  clampTemperature,
  clampTopP,
  validateMaxTokens,
  clampPresencePenalty,
  applyPromptStylePreset,
} from "../harness/contractAdapters";

describe("Tier 2 - Boundary: Features 03, 04, 05 Prompt Preview & Advanced Parameters", () => {
  beforeEach(() => {
    tauriMock.reset();
  });

  // -------------------------------------------------------------
  // Feature 04: Live Preview Error Handling & Boundary
  // -------------------------------------------------------------
  test("Boundary 4.1: surfaces 401 Unauthorized error when API key is invalid", async () => {
    tauriMock.setPromptRunError(new Error("401 Unauthorized: Invalid API Key"));

    let caughtError: any = null;
    try {
      await invoke("test_post_process_prompt_run", {
        inputText: "测试文本",
        instructions: "润色",
      });
    } catch (err: any) {
      caughtError = err;
    }

    expect(caughtError).not.toBeNull();
    expect(caughtError.message).toContain("401");
  });

  test("Boundary 4.2: surfaces 429 Rate Limit error when provider quota is exceeded", async () => {
    tauriMock.setPromptRunError(
      new Error("429 Too Many Requests: Rate limit exceeded"),
    );

    let caughtError: any = null;
    try {
      await invoke("test_post_process_prompt_run", {
        inputText: "测试文本",
        instructions: "润色",
      });
    } catch (err: any) {
      caughtError = err;
    }

    expect(caughtError).not.toBeNull();
    expect(caughtError.message).toContain("429");
  });

  test("Boundary 4.3: surfaces 500 Server Error when upstream model server fails", async () => {
    tauriMock.setPromptRunError(new Error("500 Internal Server Error"));

    let caughtError: any = null;
    try {
      await invoke("test_post_process_prompt_run", {
        inputText: "测试文本",
        instructions: "润色",
      });
    } catch (err: any) {
      caughtError = err;
    }

    expect(caughtError).not.toBeNull();
    expect(caughtError.message).toContain("500");
  });

  test("Boundary 4.4: surfaces network connection timeout error gracefully", async () => {
    tauriMock.setPromptRunError(new Error("Network timeout after 15000ms"));

    let caughtError: any = null;
    try {
      await invoke("test_post_process_prompt_run", {
        inputText: "测试文本",
        instructions: "润色",
      });
    } catch (err: any) {
      caughtError = err;
    }

    expect(caughtError).not.toBeNull();
    expect(caughtError.message).toContain("timeout");
  });

  test("Boundary 4.5: handles empty input text without throwing IPC panic", async () => {
    tauriMock.setPromptRunResult({
      content: "",
      duration_ms: 50,
      total_tokens: 0,
    });

    const res = await invoke<any>("test_post_process_prompt_run", {
      inputText: "",
      instructions: "请润色",
    });

    expect(res).toBeDefined();
    expect(res.content).toBe("");
  });

  test("Boundary 4.6: handles empty instructions by returning original input text fallback", async () => {
    tauriMock.setPromptRunResult({
      content: "原始输入文本",
      duration_ms: 10,
      total_tokens: 5,
    });

    const res = await invoke<any>("test_post_process_prompt_run", {
      inputText: "原始输入文本",
      instructions: "",
    });

    expect(res.content).toBe("原始输入文本");
  });

  test("Boundary 4.7: handles massive input text (50k characters) safely", async () => {
    const largeText = "口述测试内容。".repeat(7000); // ~49,000 chars
    tauriMock.setPromptRunResult({
      content: "处理后的大段文本",
      duration_ms: 1200,
      total_tokens: 15000,
    });

    const res = await invoke<any>("test_post_process_prompt_run", {
      inputText: largeText,
      instructions: "精简长文",
    });

    expect(res.content).toBeDefined();
    expect(
      tauriMock.getLastCall("test_post_process_prompt_run")?.args.inputText
        .length,
    ).toBe(largeText.length);
  });

  test("Boundary 4.8: handles Unicode emojis, symbols, and CJK radicals correctly", async () => {
    const complexUnicode = "🎙️ 测试语音转录：🚀 100% 准确率！【会议纪要】";
    tauriMock.setPromptRunResult({
      content: "🎙️ 会议纪要整理完成",
      duration_ms: 180,
      total_tokens: 40,
    });

    const res = await invoke<any>("test_post_process_prompt_run", {
      inputText: complexUnicode,
      instructions: "去除杂音标记",
    });

    expect(res.content).toContain("🎙️");
  });

  // -------------------------------------------------------------
  // Feature 03: Style Presets Boundary
  // -------------------------------------------------------------
  test("Boundary 3.1: rapid switching across all presets yields valid directives each time", () => {
    let currentDirective = "";
    for (const preset of PROMPT_STYLE_PRESETS) {
      currentDirective = preset.directive;
      expect(currentDirective.length).toBeGreaterThan(10);
    }
  });

  test("Boundary 3.2: style preset preserves custom template placeholder tags", () => {
    const userTemplate = "前置说明：\n{{input-text}}\n后置签名：Votype";
    const conciseDirective = PROMPT_STYLE_PRESETS[0].directive;

    const merged = applyPromptStylePreset(conciseDirective, userTemplate);
    expect(merged).toContain("{{input-text}}");
    expect(merged).toContain("精简");
  });

  test("Boundary 3.3: selecting preset on empty prompt injects cleanly without extra spacing", () => {
    const emptyPrompt = "";
    const naturalDirective = PROMPT_STYLE_PRESETS[1].directive;
    const result = applyPromptStylePreset(naturalDirective, emptyPrompt);
    expect(result).toBe(naturalDirective);
  });

  // -------------------------------------------------------------
  // Feature 05: Advanced Parameters Validation & Clamping
  // -------------------------------------------------------------
  test("Boundary 5.1: temperature value clamps strictly within [0.0, 2.0]", () => {
    expect(clampTemperature(-0.5)).toBe(0);
    expect(clampTemperature(2.5)).toBe(2);
    expect(clampTemperature(0.7)).toBe(0.7);
  });

  test("Boundary 5.2: top_p value clamps strictly within [0.0, 1.0]", () => {
    expect(clampTopP(-0.1)).toBe(0);
    expect(clampTopP(1.2)).toBe(1);
    expect(clampTopP(0.95)).toBe(0.95);
  });

  test("Boundary 5.3: max_tokens must be positive integer or null", () => {
    expect(validateMaxTokens(null)).toBeNull();
    expect(validateMaxTokens(-100)).toBeNull();
    expect(validateMaxTokens(0)).toBeNull();
    expect(validateMaxTokens(3.14)).toBeNull();
    expect(validateMaxTokens(4096)).toBe(4096);
  });

  test("Boundary 5.4: presence_penalty clamps strictly within [-2.0, 2.0]", () => {
    expect(clampPresencePenalty(-3.0)).toBe(-2);
    expect(clampPresencePenalty(3.0)).toBe(2);
    expect(clampPresencePenalty(0.0)).toBe(0);
  });
});
