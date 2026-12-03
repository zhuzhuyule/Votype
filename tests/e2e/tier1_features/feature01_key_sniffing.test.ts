import { describe, expect, test } from "bun:test";
import { detectProviderFromApiKey } from "../harness/contractAdapters";
import { API_KEY_FIXTURES } from "../harness/fixtures";

describe("Tier 1 - Feature 01: API Key Provider Sniffing", () => {
  test("Feature 1.1: identifies OpenAI project keys (sk-proj-...) as openai", () => {
    const provider = detectProviderFromApiKey(API_KEY_FIXTURES.openaiProj);
    expect(provider).toBe("openai");
  });

  test("Feature 1.2: identifies Anthropic API keys (sk-ant-...) as anthropic", () => {
    const provider = detectProviderFromApiKey(API_KEY_FIXTURES.anthropic);
    expect(provider).toBe("anthropic");
  });

  test("Feature 1.3: identifies Groq API keys (gsk_...) as groq", () => {
    const provider = detectProviderFromApiKey(API_KEY_FIXTURES.groq);
    expect(provider).toBe("groq");
  });

  test("Feature 1.4: identifies OpenRouter and Gemini API keys", () => {
    const openrouter = detectProviderFromApiKey(API_KEY_FIXTURES.openrouter);
    expect(openrouter).toBe("openrouter");

    const gemini = detectProviderFromApiKey(API_KEY_FIXTURES.gemini);
    expect(gemini).toBe("gemini");
  });

  test("Feature 1.5: identifies DeepSeek, xAI, Zhipu, and Qwen keys accurately", () => {
    expect(detectProviderFromApiKey(API_KEY_FIXTURES.deepseek)).toBe(
      "deepseek",
    );
    expect(detectProviderFromApiKey(API_KEY_FIXTURES.xai)).toBe("xai");
    expect(detectProviderFromApiKey(API_KEY_FIXTURES.zhipu)).toBe("zhipu");
    expect(detectProviderFromApiKey(API_KEY_FIXTURES.qwen)).toBe("qwen");
  });

  test("Feature 1.6: trims surrounding whitespace and newlines before sniffing", () => {
    const provider = detectProviderFromApiKey(API_KEY_FIXTURES.untrimmedGroq);
    expect(provider).toBe("groq");
  });
});
