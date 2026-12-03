import { describe, expect, test } from "bun:test";
import { parseProxyUrl, buildProxyUrl } from "../harness/contractAdapters";
import { PROXY_FIXTURES } from "../harness/fixtures";

describe("Tier 1 - Feature 11: Proxy Full URL Parsing", () => {
  test("Feature 11.1: parses standard HTTP proxy URL into host and port", () => {
    const parts = parseProxyUrl(PROXY_FIXTURES.httpStandard.raw);
    expect(parts).not.toBeNull();
    expect(parts?.protocol).toBe("http");
    expect(parts?.host).toBe("127.0.0.1");
    expect(parts?.port).toBe("7890");
    expect(parts?.username).toBe("");
    expect(parts?.password).toBe("");
  });

  test("Feature 11.2: parses standard SOCKS5 and SOCKS5H proxy URLs", () => {
    const socks5 = parseProxyUrl(PROXY_FIXTURES.socks5Standard.raw);
    expect(socks5).not.toBeNull();
    expect(socks5?.protocol).toBe("socks5");
    expect(socks5?.host).toBe("127.0.0.1");
    expect(socks5?.port).toBe("1080");

    const socks5h = parseProxyUrl(PROXY_FIXTURES.socks5hStandard.raw);
    expect(socks5h).not.toBeNull();
    expect(socks5h?.protocol).toBe("socks5h");
  });

  test("Feature 11.3: extracts and decodes username and password from authenticated proxy URL", () => {
    const parts = parseProxyUrl(PROXY_FIXTURES.withAuth.raw);
    expect(parts).not.toBeNull();
    expect(parts?.username).toBe("admin");
    expect(parts?.password).toBe("secret123");
    expect(parts?.host).toBe("proxy.lan");
    expect(parts?.port).toBe("8080");
  });

  test("Feature 11.4: automatically prepends http:// when scheme is omitted (e.g. 127.0.0.1:7890)", () => {
    const parts = parseProxyUrl(PROXY_FIXTURES.noSchemeIpPort.raw);
    expect(parts).not.toBeNull();
    expect(parts?.protocol).toBe("http");
    expect(parts?.host).toBe("127.0.0.1");
    expect(parts?.port).toBe("7890");
  });

  test("Feature 11.5: supports rebuilding full proxy URL from ProxyParts roundtrip", () => {
    const original = "http://admin:secret123@proxy.lan:8080";
    const parts = parseProxyUrl(original);
    expect(parts).not.toBeNull();
    const rebuilt = buildProxyUrl(parts!);
    expect(rebuilt).toBe(original);
  });

  test("Feature 11.6: handles IPv6 proxy addresses correctly", () => {
    const parts = parseProxyUrl(PROXY_FIXTURES.ipv6.raw);
    expect(parts).not.toBeNull();
    expect(parts?.host).toBe("[::1]");
    expect(parts?.port).toBe("8080");
  });
});
