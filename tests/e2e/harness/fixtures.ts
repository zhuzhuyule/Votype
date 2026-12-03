/**
 * E2E Test Fixtures for Votype
 * Covers features 1 through 13 with authentic payloads and test inputs.
 */

export interface ProxyFixture {
  raw: string;
  expected: {
    protocol: string;
    host: string;
    port: string;
    username: string;
    password: string;
  } | null;
}

export const API_KEY_FIXTURES = {
  openaiProj: [
    "sk-proj-",
    "abc1234567890abcdef1234567890abcdef1234567890",
  ].join(""),
  openaiLegacy: [
    "sk-",
    "abcdefghijklmnopqrstuvwxyz1234567890ABCDEFGHIJKL",
  ].join(""),
  anthropic: [
    "sk-ant-api03-",
    "abcdef1234567890abcdef1234567890abcdef-AA",
  ].join(""),
  groq: ["gsk_", "abcdef1234567890abcdefghijklmnopqrstuvwx"].join(""),
  openrouter: [
    "sk-or-v1-",
    "abcdef1234567890abcdef1234567890abcdef1234567890",
  ].join(""),
  gemini: ["AIzaSy", "Abcdef1234567890abcdef1234567890X"].join(""),
  xai: ["xai-", "abcdef1234567890abcdef1234567890abcdef"].join(""),
  deepseek: ["sk-", "0123456789abcdef", "0123456789abcdef"].join(""),
  zhipu: "0123456789abcdef0123456789abcdef.abcdefghijklmnop",
  qwen: ["sk-sp-", "abcdef1234567890abcdef"].join(""),
  moonshot: ["sk-ms-", "abcdef1234567890abcdef1234567890"].join(""),
  // Edge cases
  empty: "",
  spacesOnly: "   \n\t  ",
  untrimmedGroq: [
    "   \n  gsk_",
    "abcdef1234567890abcdefghijklmnopqrstuvwx  \t ",
  ].join(""),
  truncatedSk: "sk-",
  truncatedGsk: "gsk_",
  truncatedAnt: "sk-ant-",
  truncatedXai: "xai-",
  unknownPrefix: "custom-token-xyz-1234567890abcdef",
  bearerToken: "Bearer ya29.a0AfH6SM...",
  specialCharsKey: "sk-ant-api03-@@##$$%%^^&&**",
};

export const PROXY_FIXTURES: Record<string, ProxyFixture> = {
  httpStandard: {
    raw: "http://127.0.0.1:7890",
    expected: {
      protocol: "http",
      host: "127.0.0.1",
      port: "7890",
      username: "",
      password: "",
    },
  },
  httpsStandard: {
    raw: "https://proxy.example.com:8443",
    expected: {
      protocol: "https",
      host: "proxy.example.com",
      port: "8443",
      username: "",
      password: "",
    },
  },
  socks5Standard: {
    raw: "socks5://127.0.0.1:1080",
    expected: {
      protocol: "socks5",
      host: "127.0.0.1",
      port: "1080",
      username: "",
      password: "",
    },
  },
  socks5hStandard: {
    raw: "socks5h://127.0.0.1:1080",
    expected: {
      protocol: "socks5h",
      host: "127.0.0.1",
      port: "1080",
      username: "",
      password: "",
    },
  },
  withAuth: {
    raw: "http://admin:secret123@proxy.lan:8080",
    expected: {
      protocol: "http",
      host: "proxy.lan",
      port: "8080",
      username: "admin",
      password: "secret123",
    },
  },
  withSpecialCharAuth: {
    raw: "http://user%40corp:p%40ss%23123@192.168.1.100:3128",
    expected: {
      protocol: "http",
      host: "192.168.1.100",
      port: "3128",
      username: "user@corp",
      password: "p@ss#123",
    },
  },
  noSchemeIpPort: {
    raw: "127.0.0.1:7890",
    expected: {
      protocol: "http",
      host: "127.0.0.1",
      port: "7890",
      username: "",
      password: "",
    },
  },
  noSchemeHostPort: {
    raw: "proxy.internal.corp:8888",
    expected: {
      protocol: "http",
      host: "proxy.internal.corp",
      port: "8888",
      username: "",
      password: "",
    },
  },
  noSchemeWithAuth: {
    raw: "user:pass@10.0.0.1:8080",
    expected: {
      protocol: "http",
      host: "10.0.0.1",
      port: "8080",
      username: "user",
      password: "pass",
    },
  },
  ipv6: {
    raw: "http://[::1]:8080",
    expected: {
      protocol: "http",
      host: "[::1]",
      port: "8080",
      username: "",
      password: "",
    },
  },
  empty: {
    raw: "",
    expected: null,
  },
  whitespace: {
    raw: "   \t\n  ",
    expected: null,
  },
  unsupportedFtp: {
    raw: "ftp://127.0.0.1:21",
    expected: null,
  },
};

export const PROMPT_STYLE_PRESETS = [
  {
    id: "concise",
    nameZh: "精简",
    nameEn: "Concise",
    directive:
      "请精简以下口述内容，去除无意义口语词（如“那个”、“然后”），保持原意紧凑清晰。",
  },
  {
    id: "natural",
    nameZh: "自然",
    nameEn: "Natural",
    directive:
      "请将以下口述内容整理为自然流畅的书面表达，修正错别字、倒装句与语病。",
  },
  {
    id: "formal",
    nameZh: "公文",
    nameEn: "Formal",
    directive:
      "请将以下口述内容整理为严谨规范的公文与商务汇报格式，用词得体正式。",
  },
  {
    id: "markdown",
    nameZh: "Markdown",
    nameEn: "Markdown",
    directive:
      "请将以下内容整理为排版结构清晰的 Markdown 格式，适当添加层级标题与要点列表。",
  },
];

export const APP_RULE_CATEGORY_PRESETS = [
  {
    id: "code_editor",
    category: "CodeEditor",
    policy: "always" as const,
    apps: [
      { name: "Visual Studio Code", bundleId: "com.microsoft.VSCode" },
      { name: "Cursor", bundleId: "com.todesktop.230313mzl4w4u92" },
      { name: "Zed", bundleId: "dev.zed.Zed" },
      { name: "Sublime Text", bundleId: "com.sublimetext.4" },
    ],
  },
  {
    id: "terminal",
    category: "Terminal",
    policy: "never" as const,
    promptId: "__SKIP_POST_PROCESS__",
    apps: [
      { name: "Terminal", bundleId: "com.apple.Terminal" },
      { name: "iTerm2", bundleId: "com.googlecode.iterm2" },
      { name: "Warp", bundleId: "dev.warp.Warp-Stable" },
      { name: "Alacritty", bundleId: "org.alacritty" },
      { name: "Ghostty", bundleId: "com.mitchellh.ghostty" },
    ],
  },
  {
    id: "instant_messaging",
    category: "InstantMessaging",
    policy: "always" as const,
    apps: [
      { name: "WeChat", bundleId: "com.tencent.xinWeChat" },
      { name: "Slack", bundleId: "com.tinyspeck.slackmacgap" },
      { name: "Discord", bundleId: "com.hnc.Discord" },
      { name: "Telegram", bundleId: "ru.keepcoder.Telegram" },
    ],
  },
  {
    id: "notes_and_docs",
    category: "Notes",
    policy: "always" as const,
    apps: [
      { name: "Obsidian", bundleId: "md.obsidian" },
      { name: "Notion", bundleId: "notion.id" },
      { name: "Apple Notes", bundleId: "com.apple.Notes" },
      { name: "Typora", bundleId: "abnerworks.Typora" },
    ],
  },
];

export const VOICE_MODEL_FIXTURES = {
  chineseSenseVoice: {
    id: "sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17",
    name: "SenseVoice Small",
    languages: ["zh", "en", "yue", "ja", "ko"],
    pairedPunctuationId: "punct-zh-en-ct-transformer-2024-04-12-int8",
    isRecommendedZh: true,
  },
  englishParakeet: {
    id: "parakeet-unified-en-0.6b",
    name: "Parakeet Unified EN 0.6B",
    languages: ["en"],
    isRecommendedEn: true,
  },
  whisperMedium: {
    id: "whisper-medium",
    name: "Whisper Medium",
    languages: ["multilingual", "zh", "en"],
    hasIntrinsicPunctuation: true,
  },
  punctuationInt8: {
    id: "punct-zh-en-ct-transformer-2024-04-12-int8",
    name: "Punctuation zh+en (int8)",
    mode: "punctuation",
  },
};

export const RECOMMENDED_PROVIDER_CHAINS = {
  groq: {
    primary: {
      name: "Llama 3.3 70B Versatile",
      modelId: "llama-3.3-70b-versatile",
      providerId: "groq",
      modelType: "text" as const,
    },
    short: {
      name: "Llama 3.1 8B Instant",
      modelId: "llama-3.1-8b-instant",
      providerId: "groq",
      modelType: "text" as const,
    },
  },
  anthropic: {
    primary: {
      name: "Claude 3.5 Sonnet",
      modelId: "claude-3-5-sonnet-latest",
      providerId: "anthropic",
      modelType: "text" as const,
    },
    short: {
      name: "Claude 3.5 Haiku",
      modelId: "claude-3-5-haiku-latest",
      providerId: "anthropic",
      modelType: "text" as const,
    },
  },
  deepseek: {
    primary: {
      name: "DeepSeek Chat (V3)",
      modelId: "deepseek-chat",
      providerId: "deepseek",
      modelType: "text" as const,
    },
    short: {
      name: "DeepSeek Chat (V3)",
      modelId: "deepseek-chat",
      providerId: "deepseek",
      modelType: "text" as const,
    },
  },
  openai: {
    primary: {
      name: "GPT-4o",
      modelId: "gpt-4o",
      providerId: "openai",
      modelType: "text" as const,
    },
    short: {
      name: "GPT-4o mini",
      modelId: "gpt-4o-mini",
      providerId: "openai",
      modelType: "text" as const,
    },
  },
};
