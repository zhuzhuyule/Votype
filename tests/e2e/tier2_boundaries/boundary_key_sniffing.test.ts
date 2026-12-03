import { describe, expect, test } from "bun:test";
import { detectProviderFromApiKey } from "../harness/contractAdapters";
import { API_KEY_FIXTURES } from "../harness/fixtures";

describe("Tier 2 - Boundary: Feature 01 API Key Sniffing", () => {
  test("Boundary 1.1: empty string returns null", () => {
    expect(detectProviderFromApiKey(API_KEY_FIXTURES.empty)).toBeNull();
  });

  test("Boundary 1.2: whitespace-only input returns null", () => {
    expect(detectProviderFromApiKey(API_KEY_FIXTURES.spacesOnly)).toBeNull();
    expect(detectProviderFromApiKey("   \t\r\n   ")).toBeNull();
  });

  test("Boundary 1.3: truncated key prefixes without sufficient body return null", () => {
    expect(detectProviderFromApiKey(API_KEY_FIXTURES.truncatedSk)).toBeNull();
    expect(detectProviderFromApiKey(API_KEY_FIXTURES.truncatedGsk)).toBeNull();
    expect(detectProviderFromApiKey(API_KEY_FIXTURES.truncatedAnt)).toBeNull();
    expect(detectProviderFromApiKey(API_KEY_FIXTURES.truncatedXai)).toBeNull();
  });

  test("Boundary 1.4: unknown token format falls back to null without throwing", () => {
    expect(detectProviderFromApiKey(API_KEY_FIXTURES.unknownPrefix)).toBeNull();
    expect(detectProviderFromApiKey(API_KEY_FIXTURES.bearerToken)).toBeNull();
  });

  test("Boundary 1.5: invalid data types return null safely without exception", () => {
    expect(detectProviderFromApiKey(null as any)).toBeNull();
    expect(detectProviderFromApiKey(undefined as any)).toBeNull();
    expect(detectProviderFromApiKey(123456 as any)).toBeNull();
    expect(detectProviderFromApiKey({} as any)).toBeNull();
  });

  test("Boundary 1.6: mid-string control characters or internal newlines reject invalid keys", () => {
    expect(
      detectProviderFromApiKey("gsk_123456\n789012345678901234567890"),
    ).toBeNull();
    expect(
      detectProviderFromApiKey("sk-ant-1234\x005678901234567890"),
    ).toBeNull();
  });
});
