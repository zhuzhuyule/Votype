import { describe, expect, test, beforeEach } from "bun:test";
import { invoke } from "@tauri-apps/api/core";
import { tauriMock } from "../harness/tauriMockHarness";

describe("Tier 1 - Feature 04: Prompt Live Preview Test Run", () => {
  beforeEach(() => {
    tauriMock.reset();
  });

  test("Feature 4.1: executes test_post_process_prompt_run IPC with expected payload", async () => {
    tauriMock.setPromptRunResult({
      content: "测试输出文本",
      duration_ms: 120,
      total_tokens: 25,
    });

    const payload = {
      inputText: "我今天去超市买了苹果然后香蕉",
      instructions: "请精简表达",
      modelId: "llama-3.3-70b-versatile",
      providerId: "groq",
      temperature: 0.7,
    };

    const result = await invoke<any>("test_post_process_prompt_run", payload);
    expect(result).toBeDefined();

    const lastCall = tauriMock.getLastCall("test_post_process_prompt_run");
    expect(lastCall).toBeDefined();
    expect(lastCall?.args.inputText).toBe(payload.inputText);
    expect(lastCall?.args.instructions).toBe(payload.instructions);
  });

  test("Feature 4.2: receives and verifies polished inference text output", async () => {
    tauriMock.setPromptRunResult({
      content: "我今天去超市采购了苹果与香蕉。",
      duration_ms: 150,
      total_tokens: 30,
    });

    const result = await invoke<any>("test_post_process_prompt_run", {
      inputText: "我今天去超市买了苹果然后香蕉",
      instructions: "整理为自然流畅书面语",
    });

    expect(result.content).toBe("我今天去超市采购了苹果与香蕉。");
  });

  test("Feature 4.3: captures latency duration_ms and token consumption metrics", async () => {
    tauriMock.setPromptRunResult({
      content: "润色结果",
      duration_ms: 245,
      total_tokens: 58,
    });

    const result = await invoke<any>("test_post_process_prompt_run", {
      inputText: "样例输入",
      instructions: "样例指令",
    });

    expect(result.duration_ms).toBe(245);
    expect(result.total_tokens).toBe(58);
  });

  test("Feature 4.4: supports overriding target model and provider during test run", async () => {
    await invoke<any>("test_post_process_prompt_run", {
      inputText: "测试样例",
      instructions: "指令",
      modelId: "claude-3-5-sonnet-latest",
      providerId: "anthropic",
    });

    const lastCall = tauriMock.getLastCall("test_post_process_prompt_run");
    expect(lastCall?.args.modelId).toBe("claude-3-5-sonnet-latest");
    expect(lastCall?.args.providerId).toBe("anthropic");
  });

  test("Feature 4.5: supports setting temperature parameter for prompt test run", async () => {
    await invoke<any>("test_post_process_prompt_run", {
      inputText: "创意写作",
      instructions: "续写一段对话",
      temperature: 1.2,
    });

    const lastCall = tauriMock.getLastCall("test_post_process_prompt_run");
    expect(lastCall?.args.temperature).toBe(1.2);
  });

  test("Feature 4.6: audits invocation history in IPC harness accurately", async () => {
    expect(tauriMock.getCallsFor("test_post_process_prompt_run").length).toBe(
      0,
    );

    await invoke<any>("test_post_process_prompt_run", { inputText: "run 1" });
    await invoke<any>("test_post_process_prompt_run", { inputText: "run 2" });

    expect(tauriMock.getCallsFor("test_post_process_prompt_run").length).toBe(
      2,
    );
  });
});
