import { describe, expect, test } from "bun:test";
import { detectProviderFromApiKey } from "../src/components/settings/post-processing/providerTemplates";

describe("provider sniffing", () => {
  describe("detectProviderFromApiKey", () => {
    test("detects Anthropic keys", () => {
      expect(
        detectProviderFromApiKey(
          "sk-ant-api03-abcdef1234567890abcdef1234567890",
        ),
      ).toBe("anthropic");
    });

    test("detects Groq keys", () => {
      expect(
        detectProviderFromApiKey(
          "gsk_1234567890abcdefghijklmnopqrstuvwxyz123456",
        ),
      ).toBe("groq");
    });

    test("detects OpenRouter keys", () => {
      expect(
        detectProviderFromApiKey(
          "sk-or-v1-abcdef0123456789abcdef0123456789abcdef0123456789",
        ),
      ).toBe("openrouter");
      expect(
        detectProviderFromApiKey(
          "sk-or-abcdef0123456789abcdef0123456789abcdef0123456789",
        ),
      ).toBe("openrouter");
    });

    test("detects Google Gemini keys", () => {
      expect(
        detectProviderFromApiKey("AIzaSyD-1234567890abcdefghijklmnopqrstuv"),
      ).toBe("gemini");
    });

    test("detects xAI keys", () => {
      expect(
        detectProviderFromApiKey("xai-abcdef1234567890abcdef1234567890abcdef"),
      ).toBe("xai");
    });

    test("detects Zhipu (Bigmodel) keys", () => {
      expect(
        detectProviderFromApiKey(
          "0123456789abcdef0123456789abcdef.abcdefghijklmnop",
        ),
      ).toBe("zhipu");
    });

    test("detects Qwen (DashScope) keys", () => {
      expect(detectProviderFromApiKey("sk-sp-abcdef1234567890abcdef")).toBe(
        "qwen",
      );
      expect(detectProviderFromApiKey("sk-ws-abcdef1234567890abcdef")).toBe(
        "qwen",
      );
    });

    test("detects OpenAI project / admin / org keys", () => {
      expect(
        detectProviderFromApiKey(
          "sk-proj-abcdef1234567890abcdef1234567890abcdef1234567890",
        ),
      ).toBe("openai");
      expect(
        detectProviderFromApiKey(
          "sk-admin-abcdef1234567890abcdef1234567890abcdef1234567890",
        ),
      ).toBe("openai");
      expect(
        detectProviderFromApiKey(
          "sk-org-abcdef1234567890abcdef1234567890abcdef1234567890",
        ),
      ).toBe("openai");
    });

    test("differentiates DeepSeek 32-hex keys from OpenAI classic keys", () => {
      expect(
        detectProviderFromApiKey("sk-0123456789abcdef0123456789abcdef"),
      ).toBe("deepseek");
      // Truncated 31-hex key still detected as deepseek, not openai
      expect(
        detectProviderFromApiKey("sk-0123456789abcdef0123456789abcde"),
      ).toBe("deepseek");
      // Hex key shorter than 30 does not fall back to openai
      expect(detectProviderFromApiKey("sk-0123456789abcdef01234567")).not.toBe(
        "openai",
      );
      expect(
        detectProviderFromApiKey(
          "sk-abcdefghijklmnopqrstuvwxyz1234567890ABCDEFGHIJKL",
        ),
      ).toBe("openai");
    });

    test("detects Together AI 64-hex keys", () => {
      const togetherKey = "a".repeat(64);
      expect(detectProviderFromApiKey(togetherKey)).toBe("together");
    });

    test("handles leading and trailing whitespace, newlines and tabs", () => {
      expect(
        detectProviderFromApiKey(
          "  \n\t gsk_1234567890abcdefghijklmnopqrstuvwxyz123456 \r\n ",
        ),
      ).toBe("groq");
    });

    test("returns null for empty or invalid keys", () => {
      expect(detectProviderFromApiKey("")).toBeNull();
      expect(detectProviderFromApiKey("   ")).toBeNull();
      expect(detectProviderFromApiKey("sk-short")).toBeNull();
      expect(detectProviderFromApiKey("random-non-matching-key")).toBeNull();
      // @ts-expect-error non-string
      expect(detectProviderFromApiKey(null)).toBeNull();
      // @ts-expect-error non-string
      expect(detectProviderFromApiKey(undefined)).toBeNull();
    });

    test("accurately identifies short/truncated keys and never misclassifies vendor prefixes as openai", () => {
      // Anthropic with practical lengths
      const antShort = "sk-ant-12345678901234567";
      expect(detectProviderFromApiKey(antShort)).toBe("anthropic");
      expect(detectProviderFromApiKey(antShort)).not.toBe("openai");

      // OpenRouter with practical lengths
      const orShort1 = "sk-or-v1-12345678901234567890";
      const orShort2 = "sk-or-v1-1234567890123456789012345";
      const orNoV1 = "sk-or-12345678901234567890";
      expect(detectProviderFromApiKey(orShort1)).toBe("openrouter");
      expect(detectProviderFromApiKey(orShort1)).not.toBe("openai");
      expect(detectProviderFromApiKey(orShort2)).toBe("openrouter");
      expect(detectProviderFromApiKey(orShort2)).not.toBe("openai");
      expect(detectProviderFromApiKey(orNoV1)).toBe("openrouter");
      expect(detectProviderFromApiKey(orNoV1)).not.toBe("openai");

      // Qwen with practical lengths
      const qwenSp = "sk-sp-123456789012345678";
      const qwenWs = "sk-ws-123456789012345678";
      expect(detectProviderFromApiKey(qwenSp)).toBe("qwen");
      expect(detectProviderFromApiKey(qwenSp)).not.toBe("openai");
      expect(detectProviderFromApiKey(qwenWs)).toBe("qwen");
      expect(detectProviderFromApiKey(qwenWs)).not.toBe("openai");

      // Truncated vendor keys below minimum suffix length must return null and never fall back to openai
      expect(detectProviderFromApiKey("sk-ant-1234")).toBeNull();
      expect(detectProviderFromApiKey("sk-or-1234")).toBeNull();
      expect(detectProviderFromApiKey("sk-sp-1234")).toBeNull();
      expect(detectProviderFromApiKey("sk-ws-1234")).toBeNull();
      expect(detectProviderFromApiKey("sk-ant-1234")).not.toBe("openai");
      expect(detectProviderFromApiKey("sk-or-1234")).not.toBe("openai");
      expect(detectProviderFromApiKey("sk-sp-1234")).not.toBe("openai");
    });
  });
});
