export type ProviderTemplate = {
  id: string;
  label: string;
  baseUrl: string;
  category: string;
  modelsEndpoint?: string;
  apiFormat?: "open_ai" | "anthropic" | "acp";
  websiteUrl?: string;
  signupUrl?: string;
  freeModelProvider?: string;
};

export const RECOMMENDED_PROVIDER_TEMPLATE_IDS = [
  "groq",
  "xingchen",
  "longcat",
  "zai",
  "gitee",
] as const;

export const PROVIDER_TEMPLATES: ProviderTemplate[] = [
  {
    id: "openai",
    label: "OpenAI",
    baseUrl: "https://api.openai.com/v1",
    category: "Official",
    modelsEndpoint: "/models",
    websiteUrl: "https://platform.openai.com",
    signupUrl: "https://platform.openai.com/signup",
  },
  {
    id: "custom",
    label: "Custom API",
    baseUrl: "",
    category: "OpenAI Compatible",
    modelsEndpoint: "/models",
  },
  {
    id: "openrouter",
    label: "OpenRouter",
    baseUrl: "https://openrouter.ai/api/v1",
    category: "Official",
    modelsEndpoint: "/models",
    websiteUrl: "https://openrouter.ai",
    signupUrl: "https://openrouter.ai/keys",
  },
  {
    id: "groq",
    label: "Groq",
    baseUrl: "https://api.groq.com/openai/v1",
    category: "Official",
    modelsEndpoint: "/models",
    websiteUrl: "https://groq.com",
    signupUrl: "https://console.groq.com/keys",
  },
  {
    id: "xai",
    label: "xAI",
    baseUrl: "https://api.x.ai/v1",
    category: "Official",
    modelsEndpoint: "/models",
    websiteUrl: "https://x.ai",
    signupUrl: "https://console.x.ai",
  },
  {
    id: "anthropic",
    label: "Anthropic",
    baseUrl: "https://api.anthropic.com/v1",
    category: "Official",
    modelsEndpoint: "/models",
    websiteUrl: "https://www.anthropic.com",
    signupUrl: "https://console.anthropic.com",
  },
  {
    id: "gemini",
    label: "Gemini",
    baseUrl: "https://generativelanguage.googleapis.com/v1beta/openai",
    category: "Official",
    modelsEndpoint: "/models",
    websiteUrl: "https://ai.google.dev",
    signupUrl: "https://aistudio.google.com/apikey",
  },
  {
    id: "deepseek",
    label: "DeepSeek",
    baseUrl: "https://api.deepseek.com/v1",
    category: "OpenAI Compatible",
    modelsEndpoint: "/models",
    websiteUrl: "https://www.deepseek.com",
    signupUrl: "https://platform.deepseek.com/sign_up",
  },
  {
    id: "together",
    label: "Together AI",
    baseUrl: "https://api.together.xyz/v1",
    category: "OpenAI Compatible",
    modelsEndpoint: "/models",
    websiteUrl: "https://www.together.ai",
    signupUrl: "https://api.together.ai/signin",
  },
  {
    id: "fireworks",
    label: "Fireworks AI",
    baseUrl: "https://api.fireworks.ai/inference/v1",
    category: "OpenAI Compatible",
    modelsEndpoint: "/models",
    websiteUrl: "https://fireworks.ai",
    signupUrl: "https://fireworks.ai/login",
  },
  {
    id: "siliconflow",
    label: "SiliconFlow",
    baseUrl: "https://api.siliconflow.com/v1",
    category: "OpenAI Compatible",
    modelsEndpoint: "/models",
    websiteUrl: "https://siliconflow.cn",
    signupUrl: "https://cloud.siliconflow.cn/account/ak",
  },
  {
    id: "zai",
    label: "Z.AI",
    baseUrl: "https://api.z.ai/api/paas/v4",
    category: "OpenAI Compatible",
    modelsEndpoint: "/models",
    websiteUrl: "https://z.ai",
    signupUrl: "https://z.ai",
  },
  {
    id: "gitee",
    label: "Gitee AI",
    baseUrl: "https://ai.gitee.com/v1",
    category: "OpenAI Compatible",
    modelsEndpoint: "/models",
    websiteUrl: "https://ai.gitee.com",
    signupUrl: "https://ai.gitee.com/dashboard/settings/tokens",
    freeModelProvider: "gitee",
  },
  {
    id: "minimax",
    label: "MiniMax",
    baseUrl: "https://api.minimaxi.com/v1",
    category: "OpenAI Compatible",
    modelsEndpoint: "/models",
    websiteUrl: "https://www.minimaxi.com",
    signupUrl:
      "https://platform.minimaxi.com/user-center/basic-information/interface-key",
  },
  {
    id: "moonshot",
    label: "Moonshot",
    baseUrl: "https://api.moonshot.cn/v1",
    category: "OpenAI Compatible",
    modelsEndpoint: "/models",
    websiteUrl: "https://www.moonshot.cn",
    signupUrl: "https://platform.moonshot.cn/console/api-keys",
  },
  {
    id: "perplexity",
    label: "Perplexity",
    baseUrl: "https://api.perplexity.ai",
    category: "OpenAI Compatible",
    modelsEndpoint: "/models",
    websiteUrl: "https://www.perplexity.ai",
    signupUrl: "https://docs.perplexity.ai/guides/getting-started",
  },
  {
    id: "qwen",
    label: "Qwen",
    baseUrl: "https://dashscope.aliyuncs.com/compatible-mode/v1",
    category: "OpenAI Compatible",
    modelsEndpoint: "/models",
    websiteUrl: "https://help.aliyun.com/zh/model-studio",
    signupUrl: "https://bailian.console.aliyun.com/#/api-key",
  },
  {
    id: "stepfun",
    label: "StepFun",
    baseUrl: "https://api.stepfun.com/v1",
    category: "OpenAI Compatible",
    modelsEndpoint: "/models",
    websiteUrl: "https://www.stepfun.com",
    signupUrl: "https://platform.stepfun.com/interface-key",
  },
  {
    id: "doubao",
    label: "Doubao",
    baseUrl: "https://ark.cn-beijing.volces.com/api/v3",
    category: "OpenAI Compatible",
    modelsEndpoint: "/models",
    websiteUrl: "https://www.volcengine.com/product/doubao",
    signupUrl: "https://console.volcengine.com/ark",
  },
  {
    id: "baichuan",
    label: "Baichuan",
    baseUrl: "https://api.baichuan-ai.com/v1",
    category: "OpenAI Compatible",
    modelsEndpoint: "/models",
    websiteUrl: "https://www.baichuan-ai.com",
    signupUrl: "https://platform.baichuan-ai.com/console/apikey",
  },
  {
    id: "ollama",
    label: "Ollama",
    baseUrl: "http://localhost:11434/v1",
    category: "Local",
    modelsEndpoint: "/models",
    websiteUrl: "https://ollama.com",
  },
  {
    id: "lmstudio",
    label: "LM Studio",
    baseUrl: "http://localhost:1234/v1",
    category: "Local",
    modelsEndpoint: "/models",
    websiteUrl: "https://lmstudio.ai",
  },
  {
    id: "localai",
    label: "LocalAI",
    baseUrl: "http://localhost:8080/v1",
    category: "Local",
    modelsEndpoint: "/models",
    websiteUrl: "https://localai.io",
  },
  {
    id: "vllm",
    label: "vLLM",
    baseUrl: "http://localhost:8000/v1",
    category: "Local",
    modelsEndpoint: "/models",
    websiteUrl: "https://docs.vllm.ai",
  },
  {
    id: "xinference",
    label: "Xinference",
    baseUrl: "http://localhost:9997/v1",
    category: "Local",
    modelsEndpoint: "/models",
    websiteUrl: "https://inference.readthedocs.io",
  },
  {
    id: "omlx",
    label: "oMLX",
    baseUrl: "http://localhost:8000/v1",
    category: "Local",
    modelsEndpoint: "/models",
    websiteUrl: "https://github.com/nickam/omlx",
  },
  {
    id: "xingchen",
    label: "讯飞星辰", // i18n-ignore (brand name)
    baseUrl: "https://maas-api.cn-huabei-1.xf-yun.com/v2",
    category: "Official",
    modelsEndpoint: "/models",
    websiteUrl: "https://maas.xfyun.cn",
    signupUrl: "https://maas.xfyun.cn/modelService",
    freeModelProvider: "xunfei",
  },
  {
    id: "zhipu",
    label: "Bigmodel",
    baseUrl: "https://open.bigmodel.cn/api/paas/v4",
    category: "OpenAI Compatible",
    modelsEndpoint: "/models",
    websiteUrl: "https://open.bigmodel.cn",
    signupUrl: "https://open.bigmodel.cn/usercenter/apikeys",
  },
  {
    id: "longcat",
    label: "LongCat",
    baseUrl: "https://api.longcat.chat/openai",
    category: "OpenAI Compatible",
    modelsEndpoint: "/models",
    websiteUrl: "https://longcat.chat",
    signupUrl: "https://longcat.chat/platform/api_keys",
  },
  {
    id: "apple_intelligence",
    label: "Apple Intelligence",
    baseUrl: "apple-intelligence://",
    category: "Local",
  },
  {
    id: "acp_agy",
    label: "Antigravity (ACP)",
    baseUrl: "acp://agy",
    category: "Local",
    apiFormat: "acp",
  },
  {
    id: "acp_opencode",
    label: "OpenCode (ACP)",
    baseUrl: "acp://opencode",
    category: "Local",
    apiFormat: "acp",
  },
  {
    id: "acp_gemini",
    label: "Gemini CLI (ACP)",
    baseUrl: "acp://gemini",
    category: "Local",
    apiFormat: "acp",
  },
];

/**
 * 根据粘贴的 API 密钥特征前缀与格式，智能检测匹配的服务商 ID。
 * 未能明确匹配或输入无效时返回 null。
 */
export function detectProviderFromApiKey(apiKey: string): string | null {
  if (!apiKey || typeof apiKey !== "string") {
    return null;
  }

  const key = apiKey.trim();
  if (key.length < 10) {
    return null;
  }

  // Tier 1: 绝对特征前缀匹配
  if (/^sk-ant-[a-zA-Z0-9_\-]{8,}$/i.test(key)) {
    return "anthropic";
  }
  if (/^gsk_[a-zA-Z0-9]{8,}$/i.test(key)) {
    return "groq";
  }
  if (/^sk-or(-v1)?-[a-zA-Z0-9_\-]{8,}$/i.test(key)) {
    return "openrouter";
  }
  if (/^AIza(Sy)?[0-9A-Za-z_\-]{16,}$/.test(key)) {
    return "gemini";
  }
  if (/^xai-[a-zA-Z0-9]{8,}$/i.test(key)) {
    return "xai";
  }
  if (/^[a-fA-F0-9]{32}\.[a-zA-Z0-9]{16}$/.test(key)) {
    return "zhipu";
  }
  if (/^sk-(sp|ws)-[a-zA-Z0-9_\-]{8,}$/i.test(key)) {
    return "qwen";
  }
  if (/^sk-(proj|admin|org)-[a-zA-Z0-9_\-]{8,}$/i.test(key)) {
    return "openai";
  }

  // Tier 2: sk- 前缀特征分流
  // DeepSeek 格式：sk- 紧跟 32 位十六进制字符（或略有截断的 30~32 位），总长 33~35 位
  if (/^sk-[0-9a-fA-F]{30,32}$/.test(key)) {
    return "deepseek";
  }

  // Tier 3: 通用 sk- 兜底至 OpenAI
  // 必须显式排除已知属于其他厂商或已被 Tier 1/2 分流的特定前缀，防止因截断或异常格式被误劫持为 OpenAI
  const hasExcludedVendorPrefix =
    /^sk-(ant|or(-v1)?|sp|ws|proj|admin|org)-/i.test(key);

  // 纯十六进制串（不含 g-z 等字符）长度在 20~32 之间很可能是破损的 DeepSeek 密钥，避免误识别为 OpenAI
  const isLikelyHexKey = /^sk-[0-9a-fA-F]{20,32}$/.test(key);

  if (
    !hasExcludedVendorPrefix &&
    !isLikelyHexKey &&
    /^sk-[a-zA-Z0-9_\-]{20,}$/.test(key)
  ) {
    return "openai";
  }

  // Tier 4: 特殊非前缀服务商识别（如 Together AI 为 64 位纯十六进制散列）
  if (/^[a-fA-F0-9]{64}$/.test(key)) {
    return "together";
  }

  return null;
}
