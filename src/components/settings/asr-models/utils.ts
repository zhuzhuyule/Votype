// Utility functions for ASR Models Settings

import type { ModelInfo } from "../../../lib/types";
import { KNOWN_LANGUAGE_KEYS, RECOMMENDED_COMBO_PUNCT_ID } from "./constants";
import type { LanguageKey, ModeKey, SizeBucket, TypeKey } from "./types";

/**
 * Parse language keys from a model's tags or ID
 */
const KNOWN_FILTER_LANGUAGES = new Set<LanguageKey>(
  KNOWN_LANGUAGE_KEYS.filter((k) => k !== "multilingual" && k !== "other"),
);

const normalizeLanguageCode = (raw: string): LanguageKey | null => {
  const lower = raw.trim().toLowerCase();
  if (!lower) return null;
  const base = lower.split(/[-_]/)[0];
  if (base === "cmn" || base === "zh") return "zh";
  if (base === "yue" || base === "ct" || base === "cantonese") return "yue";
  if (KNOWN_FILTER_LANGUAGES.has(base as LanguageKey)) {
    return base as LanguageKey;
  }
  return null;
};

export const parseLanguageKeys = (model: ModelInfo): LanguageKey[] => {
  // Prefer structured schema v2 `supported_languages` when present
  if (model.supported_languages && model.supported_languages.length > 0) {
    const normalized = new Set<LanguageKey>();
    for (const code of model.supported_languages) {
      const mapped = normalizeLanguageCode(code);
      if (mapped) normalized.add(mapped);
    }
    const found = Array.from(normalized);
    if (model.supported_languages.length > 1) {
      return ["multilingual", ...found];
    }
    return found.length > 0 ? found : ["other"];
  }

  // Fallback to explicit user tags (e.g. custom URL models)
  if (model.tags && model.tags.length > 0) {
    const explicit = model.tags.filter((t) =>
      KNOWN_LANGUAGE_KEYS.includes(t as LanguageKey),
    ) as LanguageKey[];
    if (explicit.length > 0) return explicit;
  }

  const id = (model.id ?? "").toLowerCase();
  const tokenSet = new Set<LanguageKey>();

  // Parse language tokens from ID
  const re = /(^|[-_])(zh|yue|ct|cantonese|en|ja|ko|de|es|fr|ru)(?=([-_]|$))/g;
  for (const match of id.matchAll(re)) {
    const tok = match[2];
    if (tok === "ct" || tok === "cantonese") {
      tokenSet.add("yue");
    } else {
      tokenSet.add(tok as LanguageKey);
    }
  }

  const found = Array.from(tokenSet);
  if (found.length >= 2) return ["multilingual", ...found];
  if (found.length === 1) return found;
  return ["other"];
};

export const getScoreBadgeColor = (
  score: number,
): "green" | "blue" | "amber" => {
  if (score >= 0.85) return "green";
  if (score >= 0.65) return "blue";
  return "amber";
};

export const getModelScorePercentages = (
  model: ModelInfo,
): { accuracy: number | null; speed: number | null } => {
  const hasAccuracy =
    Number.isFinite(model.accuracy_score) && model.accuracy_score > 0;
  // Catalog assigns a fallback 0.1 speed floor when no benchmarks exist at all.
  const hasSpeed =
    Number.isFinite(model.speed_score) &&
    model.speed_score > 0 &&
    (hasAccuracy || model.speed_score > 0.15);

  return {
    accuracy: hasAccuracy ? Math.round(model.accuracy_score * 100) : null,
    speed: hasSpeed ? Math.round(model.speed_score * 100) : null,
  };
};

/**
 * Get the mode key for a model (asr or punctuation)
 */
export const getModeKey = (m: ModelInfo): ModeKey =>
  m.id.startsWith("punct-") ? "punctuation" : "asr";

/**
 * Get the type key for a model.
 *
 * Local GGUF models run through transcribe.cpp; StreamAsr models run through
 * the built-in static MNN engine (categorized under "other").
 */
export const getTypeKey = (m: ModelInfo): TypeKey => {
  if (m.engine_type === "StreamAsr") return "other";
  const id = (m.id ?? "").toLowerCase();
  if (id.startsWith("punct-")) return "other";
  if (id.includes("whisper")) return "whisper";
  if (id.includes("parakeet")) return "parakeet";
  if (id.includes("moonshine")) return "moonshine";
  if (id.includes("sensevoice") || id.includes("sense-voice"))
    return "sensevoice";
  if (id.includes("zipformer")) return "zipformer";
  if (id.includes("paraformer")) return "paraformer";
  return "other";
};

/**
 * Ordering function for mode keys
 */
export const orderMode = (k: ModeKey): number => (k === "asr" ? 0 : 1);

/**
 * Ordering function for type keys
 */
export const orderType = (k: TypeKey): number => {
  const order: Record<TypeKey, number> = {
    whisper: 0,
    parakeet: 1,
    moonshine: 2,
    sensevoice: 3,
    zipformer: 4,
    paraformer: 5,
    other: 99,
  };
  return order[k] ?? 99;
};

/**
 * Ordering function for language keys
 */
export const orderLanguage = (k: LanguageKey): number => {
  switch (k) {
    case "multilingual":
      return 0;
    case "zh":
      return 1;
    case "en":
      return 2;
    case "yue":
      return 3;
    case "ja":
      return 4;
    case "ko":
      return 5;
    case "de":
      return 6;
    case "es":
      return 7;
    case "fr":
      return 8;
    case "ru":
      return 9;
    case "other":
      return 99;
  }
};

/**
 * Categorize model size into bucket
 */
export const sizeBucket = (sizeMb?: number): SizeBucket => {
  if (sizeMb == null || !Number.isFinite(sizeMb)) return "unknown";
  if (sizeMb < 100) return "small";
  if (sizeMb < 500) return "medium";
  return "large";
};

/**
 * Toggle a value in a Set (add if not present, remove if present)
 */
export const toggleSetValue = <T>(set: Set<T>, value: T): Set<T> => {
  const next = new Set(set);
  if (next.has(value)) {
    next.delete(value);
  } else {
    next.add(value);
  }
  return next;
};

/**
 * Return paired punctuation model ID for an ASR model.
 * Matches SenseVoice models (both SenseVoiceSmall and historical IDs).
 */
export function getPairedPunctuationModelId(asrModelId: string): string | null {
  if (!asrModelId || typeof asrModelId !== "string") return null;
  const lower = asrModelId.toLowerCase();
  if (lower.startsWith("punct-")) return null;
  if (lower.includes("sensevoice") || lower.includes("sense-voice")) {
    return RECOMMENDED_COMBO_PUNCT_ID;
  }
  return null;
}

/**
 * Check if a model has or needs a paired punctuation model.
 */
export function getPairedPunctuationForModel(model: any): string | null {
  if (!model) return null;
  if (model.hasIntrinsicPunctuation) return null;
  if (model.pairedPunctuationId) return model.pairedPunctuationId;
  return getPairedPunctuationModelId(model.id || "");
}

/**
 * Recommend a voice model based on user locale or environment preferences.
 */
export function getRecommendedVoiceModelForLocale(
  locale: string | null | undefined,
  catalog?: ModelInfo[],
): ModelInfo | null {
  if (catalog && catalog.length === 0) return null;
  const list = catalog || [];

  if (!locale || typeof locale !== "string" || !locale.trim()) {
    return (
      list.find((m) => (m.id || "").toLowerCase().includes("whisper")) ??
      list[0] ??
      null
    );
  }

  const norm = locale.trim().toLowerCase().split(/[-_]/)[0];
  if (norm === "zh" || norm === "cmn" || norm === "yue") {
    return (
      list.find(
        (m) =>
          (m.id || "").toLowerCase().includes("sensevoice") ||
          (m.id || "").toLowerCase().includes("sense-voice"),
      ) ??
      list.find((m) => (m.id || "").toLowerCase().includes("whisper")) ??
      list[0] ??
      null
    );
  }

  if (norm === "en") {
    return (
      list.find((m) => (m.id || "").toLowerCase().includes("parakeet")) ??
      list.find((m) => (m.id || "").toLowerCase().includes("whisper")) ??
      list[0] ??
      null
    );
  }

  return (
    list.find((m) => (m.id || "").toLowerCase().includes("whisper")) ??
    list[0] ??
    null
  );
}
