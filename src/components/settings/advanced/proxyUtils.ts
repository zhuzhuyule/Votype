export type ProxyProtocol = "http" | "https" | "socks5" | "socks5h";

export const PROXY_PROTOCOLS: readonly ProxyProtocol[] = [
  "http",
  "https",
  "socks5",
  "socks5h",
] as const;

export interface ProxyParts {
  protocol: ProxyProtocol;
  host: string;
  port: string;
  username: string;
  password: string;
}

export const DEFAULT_PROXY_PARTS: Readonly<ProxyParts> = Object.freeze({
  protocol: "http",
  host: "",
  port: "",
  username: "",
  password: "",
});

/**
 * 健壮解析整串代理地址
 * 支持协议头（http/https/socks5/socks5h）、无协议地址（自动补全 http）、
 * 用户名密码编解码、IPv6 地址与异常输入容错。
 *
 * @param rawUrl 待解析的代理字符串
 * @returns 成功返回 ProxyParts，格式非法或无效时返回 null，绝不抛出异常
 */
export function parseProxyUrl(rawUrl: string): ProxyParts | null {
  if (!rawUrl || typeof rawUrl !== "string") {
    return null;
  }

  const trimmed = rawUrl.trim();
  if (!trimmed) {
    return null;
  }

  const schemeMatch = trimmed.match(/^([a-zA-Z][a-zA-Z0-9+.-]*):\/\//);
  let protocol: ProxyProtocol = "http";
  let normalized = trimmed;

  if (schemeMatch) {
    const rawProto = schemeMatch[1].toLowerCase();
    if (!PROXY_PROTOCOLS.includes(rawProto as ProxyProtocol)) {
      return null;
    }
    protocol = rawProto as ProxyProtocol;
    normalized = "http://" + trimmed.slice(schemeMatch[0].length);
  } else {
    if (trimmed.startsWith("//")) {
      return null;
    }
    normalized = "http://" + trimmed;
  }

  try {
    const parsed = new URL(normalized);
    if (!parsed.hostname) {
      return null;
    }

    if (parsed.port) {
      const portNum = Number(parsed.port);
      if (
        !/^\d+$/.test(parsed.port) ||
        Number.isNaN(portNum) ||
        portNum <= 0 ||
        portNum > 65535
      ) {
        return null;
      }
    }

    const safeDecode = (value: string): string => {
      try {
        return decodeURIComponent(value);
      } catch {
        return value;
      }
    };

    return {
      protocol,
      host: parsed.hostname,
      port: parsed.port || "",
      username: safeDecode(parsed.username),
      password: safeDecode(parsed.password),
    };
  } catch {
    return null;
  }
}

/**
 * 将 ProxyParts 拼装为标准代理 URL 字符串
 */
export function buildProxyUrl(parts: ProxyParts): string {
  const { protocol, host, port, username, password } = parts;
  if (!host) return "";

  const auth =
    username && password
      ? `${encodeURIComponent(username)}:${encodeURIComponent(password)}@`
      : username
        ? `${encodeURIComponent(username)}@`
        : "";

  const portPart = port ? `:${port}` : "";
  return `${protocol}://${auth}${host}${portPart}`;
}
