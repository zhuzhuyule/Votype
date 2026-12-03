import { describe, expect, test } from "bun:test";
import { parseProxyUrl } from "../harness/contractAdapters";
import { PROXY_FIXTURES } from "../harness/fixtures";

describe("Tier 2 - Boundary: Feature 11 Proxy URL Parsing", () => {
  test("Boundary 11.1: empty string returns null", () => {
    expect(parseProxyUrl(PROXY_FIXTURES.empty.raw)).toBeNull();
  });

  test("Boundary 11.2: whitespace-only string returns null", () => {
    expect(parseProxyUrl(PROXY_FIXTURES.whitespace.raw)).toBeNull();
  });

  test("Boundary 11.3: unsupported protocols (ftp, ssh, ws, javascript) return null", () => {
    expect(parseProxyUrl(PROXY_FIXTURES.unsupportedFtp.raw)).toBeNull();
    expect(parseProxyUrl("ssh://127.0.0.1:22")).toBeNull();
    expect(parseProxyUrl("ws://127.0.0.1:8080")).toBeNull();
    expect(parseProxyUrl("javascript:alert(1)")).toBeNull();
  });

  test("Boundary 11.4: out-of-range port numbers (> 65535 or negative) return null", () => {
    expect(parseProxyUrl("http://127.0.0.1:99999")).toBeNull();
    expect(parseProxyUrl("http://127.0.0.1:70000")).toBeNull();
    expect(parseProxyUrl("http://127.0.0.1:-80")).toBeNull();
  });

  test("Boundary 11.5: non-numeric port strings return null", () => {
    expect(parseProxyUrl("http://127.0.0.1:abc")).toBeNull();
    expect(parseProxyUrl("http://127.0.0.1:80a")).toBeNull();
  });

  test("Boundary 11.6: missing host returns null", () => {
    expect(parseProxyUrl("http://")).toBeNull();
    expect(parseProxyUrl("http://:8080")).toBeNull();
  });

  test("Boundary 11.7: percent-encoded credentials decode special characters accurately", () => {
    const parts = parseProxyUrl(PROXY_FIXTURES.withSpecialCharAuth.raw);
    expect(parts).not.toBeNull();
    expect(parts?.username).toBe("user@corp");
    expect(parts?.password).toBe("p@ss#123");
  });

  test("Boundary 11.8: host without port parses with empty string port", () => {
    const parts = parseProxyUrl("http://proxy.corp.internal");
    expect(parts).not.toBeNull();
    expect(parts?.host).toBe("proxy.corp.internal");
    expect(parts?.port).toBe("");
  });
});
