import { describe, expect, test } from "bun:test";
import {
  parseProxyUrl,
  buildProxyUrl,
  DEFAULT_PROXY_PARTS,
} from "../src/components/settings/advanced/proxyUtils";

describe("proxyUtils", () => {
  describe("parseProxyUrl", () => {
    test("parses standard URLs with explicit protocol", () => {
      expect(parseProxyUrl("http://127.0.0.1:7890")).toEqual({
        protocol: "http",
        host: "127.0.0.1",
        port: "7890",
        username: "",
        password: "",
      });

      expect(parseProxyUrl("https://proxy.corp.com:8443")).toEqual({
        protocol: "https",
        host: "proxy.corp.com",
        port: "8443",
        username: "",
        password: "",
      });

      expect(parseProxyUrl("socks5://127.0.0.1:1080")).toEqual({
        protocol: "socks5",
        host: "127.0.0.1",
        port: "1080",
        username: "",
        password: "",
      });

      expect(parseProxyUrl("socks5h://proxy.internal:1080")).toEqual({
        protocol: "socks5h",
        host: "proxy.internal",
        port: "1080",
        username: "",
        password: "",
      });
    });

    test("handles case-insensitive protocol inputs", () => {
      expect(parseProxyUrl("SOCKS5://127.0.0.1:1080")).toEqual({
        protocol: "socks5",
        host: "127.0.0.1",
        port: "1080",
        username: "",
        password: "",
      });
      expect(parseProxyUrl("HTTP://127.0.0.1:7890")?.protocol).toBe("http");
    });

    test("automatically defaults to http for address without protocol", () => {
      expect(parseProxyUrl("127.0.0.1:7890")).toEqual({
        protocol: "http",
        host: "127.0.0.1",
        port: "7890",
        username: "",
        password: "",
      });

      expect(parseProxyUrl("proxy.example.com:1080")).toEqual({
        protocol: "http",
        host: "proxy.example.com",
        port: "1080",
        username: "",
        password: "",
      });

      expect(parseProxyUrl("proxy.internal")).toEqual({
        protocol: "http",
        host: "proxy.internal",
        port: "",
        username: "",
        password: "",
      });
    });

    test("parses credentials with url encoding support", () => {
      expect(parseProxyUrl("http://admin:secret123@10.0.0.1:8080")).toEqual({
        protocol: "http",
        host: "10.0.0.1",
        port: "8080",
        username: "admin",
        password: "secret123",
      });

      expect(
        parseProxyUrl("http://user%40mail.com:p%40ss%3Aword@127.0.0.1:7890"),
      ).toEqual({
        protocol: "http",
        host: "127.0.0.1",
        port: "7890",
        username: "user@mail.com",
        password: "p@ss:word",
      });

      expect(parseProxyUrl("user:pass@127.0.0.1:7890")).toEqual({
        protocol: "http",
        host: "127.0.0.1",
        port: "7890",
        username: "user",
        password: "pass",
      });
    });

    test("returns null for invalid or unsupported protocol inputs", () => {
      expect(parseProxyUrl("")).toBeNull();
      expect(parseProxyUrl("   ")).toBeNull();
      expect(parseProxyUrl("//malformed")).toBeNull();
      expect(parseProxyUrl("ftp://127.0.0.1:21")).toBeNull();
      expect(parseProxyUrl("ssh://host:22")).toBeNull();
      expect(parseProxyUrl("http://")).toBeNull();
      expect(parseProxyUrl(":::")).toBeNull();
      // @ts-expect-error non-string
      expect(parseProxyUrl(null)).toBeNull();
      // @ts-expect-error non-string
      expect(parseProxyUrl(undefined)).toBeNull();
    });
  });

  describe("buildProxyUrl", () => {
    test("builds plain URL without auth", () => {
      expect(
        buildProxyUrl({
          protocol: "http",
          host: "127.0.0.1",
          port: "7890",
          username: "",
          password: "",
        }),
      ).toBe("http://127.0.0.1:7890");
    });

    test("builds URL with credentials", () => {
      expect(
        buildProxyUrl({
          protocol: "socks5",
          host: "10.0.0.1",
          port: "1080",
          username: "admin",
          password: "password123",
        }),
      ).toBe("socks5://admin:password123@10.0.0.1:1080");
    });

    test("returns empty string if host is missing", () => {
      expect(buildProxyUrl(DEFAULT_PROXY_PARTS)).toBe("");
    });

    test("round-trips parsed proxy parts", () => {
      const original = "socks5://user:pass@127.0.0.1:1080";
      const parts = parseProxyUrl(original);
      expect(parts).not.toBeNull();
      if (!parts) return;
      expect(buildProxyUrl(parts)).toBe(original);
    });
  });
});
