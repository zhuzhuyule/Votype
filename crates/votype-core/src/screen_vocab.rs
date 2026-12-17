//! Dynamic session-only screen vocabulary extractor.
//! Enforces independent quotas: max 10 English terms, max 6 Chinese terms.
//! Chinese terms come strictly from bounded entities (selection, window title,
//! bracketed spans) — never full-screen segmentation.

use crate::redact::redact_sensitive_text;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const MAX_ENGLISH_TERMS: usize = 10;
pub const MAX_CHINESE_TERMS: usize = 6;

const ENGLISH_STOPWORDS: &[&str] = &[
    "the",
    "and",
    "for",
    "with",
    "that",
    "this",
    "from",
    "have",
    "will",
    "your",
    "into",
    "about",
    "there",
    "their",
    "which",
    "would",
    "could",
    "should",
    "function",
    "const",
    "return",
    "import",
    "export",
    "default",
    "class",
    "public",
    "private",
    "static",
    "async",
    "await",
    "true",
    "false",
    "null",
    "none",
    "undefined",
    "string",
    "number",
    "boolean",
    "object",
    "array",
    "settings",
    "button",
    "window",
    "search",
    "cancel",
    "delete",
    "update",
    "create",
    "select",
    "option",
    "status",
    "error",
    "warning",
    "debug",
    "model",
    "models",
    "files",
    "folder",
    "close",
    "open",
    "click",
    "press",
    "enter",
    "shift",
    "space",
    "table",
    "value",
    "index",
    "count",
    "total",
    "state",
    "props",
    "style",
    "width",
    "height",
    "color",
    "title",
    "label",
    "input",
    "output",
    "orderid",
    "release",
    "built",
    "phone",
    "card",
    "redirect",
    "endpoint",
    "openai",
    "github",
    "google",
    "token",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenVocabInput {
    pub app_name: Option<String>,
    pub window_title: Option<String>,
    pub selection_text: Option<String>,
    pub screen_body_text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenVocabResult {
    pub english_terms: Vec<String>,
    pub chinese_terms: Vec<String>,
    pub all_terms: Vec<String>,
}

impl ScreenVocabResult {
    pub fn is_empty(&self) -> bool {
        self.all_terms.is_empty()
    }
}

pub fn extract_screen_hotwords(input: &ScreenVocabInput) -> ScreenVocabResult {
    let stopwords: HashSet<&str> = ENGLISH_STOPWORDS.iter().copied().collect();

    let safe_title = input
        .window_title
        .as_deref()
        .map(redact_sensitive_text)
        .unwrap_or_default();
    let safe_selection = input
        .selection_text
        .as_deref()
        .map(redact_sensitive_text)
        .unwrap_or_default();
    let safe_body = redact_sensitive_text(&input.screen_body_text);

    // --- English terms (max 10) ---
    let mut english_terms = Vec::with_capacity(MAX_ENGLISH_TERMS);
    let mut seen_en = HashSet::new();

    for source in [&safe_selection, &safe_title, &safe_body] {
        for raw_tok in split_english_candidates(source) {
            if english_terms.len() >= MAX_ENGLISH_TERMS {
                break;
            }
            if !is_valid_english_term(raw_tok, &stopwords) {
                continue;
            }
            let key = raw_tok.to_ascii_lowercase();
            if seen_en.insert(key) {
                english_terms.push(raw_tok.to_string());
            }
        }
        if english_terms.len() >= MAX_ENGLISH_TERMS {
            break;
        }
    }

    // --- Chinese terms (max 6, bounded sources only!) ---
    let mut chinese_terms = Vec::with_capacity(MAX_CHINESE_TERMS);
    let mut seen_zh = HashSet::new();
    let app_lower = input
        .app_name
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    let mut push_zh = |cand: &str| {
        if chinese_terms.len() >= MAX_CHINESE_TERMS {
            return;
        }
        let cleaned = cand.trim();
        let cjk_count = cleaned.chars().filter(|c| is_cjk(*c)).count();
        let total_chars = cleaned.chars().count();
        if cjk_count < 2 || total_chars > 12 {
            return;
        }
        if cleaned.contains("已脱敏") {
            return;
        }
        if !app_lower.is_empty() && cleaned.to_ascii_lowercase() == app_lower {
            return;
        }
        if seen_zh.insert(cleaned.to_string()) {
            chinese_terms.push(cleaned.to_string());
        }
    };

    // 1. Bounded selection spans
    for seg in safe_selection.split(|c: char| {
        c.is_whitespace() || matches!(c, ',' | '，' | '。' | ';' | '；' | ':' | '：' | '|' | '/')
    }) {
        push_zh(seg);
    }

    // 2. Window title segments (minus app name)
    for seg in safe_title.split(['-', '—', '–', '|', '·', '/']) {
        push_zh(seg);
    }

    // 3. Bracketed entities from screen body (《》【】[]「」『』)
    for entity in extract_bracketed_entities(&safe_body) {
        push_zh(entity);
    }

    let mut all_terms = Vec::with_capacity(english_terms.len() + chinese_terms.len());
    all_terms.extend(english_terms.iter().cloned());
    all_terms.extend(chinese_terms.iter().cloned());

    ScreenVocabResult {
        english_terms,
        chinese_terms,
        all_terms,
    }
}

fn split_english_candidates(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for word in text.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '"' | '\'' | '<' | '>' | '`'
            )
    }) {
        let trimmed = word.trim_matches(|c: char| matches!(c, '.' | ':' | '!' | '?' | '/' | '\\'));
        if trimmed.is_empty() {
            continue;
        }
        // Skip URLs and UUIDs immediately before sub-splitting
        if trimmed.starts_with("http://")
            || trimmed.starts_with("https://")
            || is_uuid_like(trimmed)
        {
            continue;
        }
        out.push(trimmed);
    }
    out
}

fn is_valid_english_term(tok: &str, stopwords: &HashSet<&str>) -> bool {
    let len = tok.len();
    if !(3..=32).contains(&len) {
        return false;
    }
    if !tok
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+'))
    {
        return false;
    }
    if !tok.bytes().any(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    if is_uuid_like(tok) || is_hex_hash(tok) || is_version_or_timestamp(tok) {
        return false;
    }
    if is_ocr_left_edge_fragment(tok) {
        return false;
    }
    let lower = tok.to_ascii_lowercase();
    if stopwords.contains(lower.as_str()) {
        return false;
    }
    // Prefer technical identifiers: CamelCase, ALLCAPS>=3, contains digits/underscore/hyphen, or capitalized proper noun
    let has_upper = tok.bytes().any(|b| b.is_ascii_uppercase());
    let has_symbol = tok.bytes().any(|b| matches!(b, b'_' | b'-' | b'+'));
    let has_digit = tok.bytes().any(|b| b.is_ascii_digit());
    has_upper || has_symbol || has_digit
}

/// Detects pure-lowercase double-consonant leading OCR left-edge fragments
/// (clipped words along window borders such as `"tting-started"`, `"ssword_reset"`,
/// `"llback_fn"`, `"rd-party"`, `"nt-end"`, `"rk-tree"`) while preserving valid
/// technical identifiers and standard English onset clusters.
pub fn is_ocr_left_edge_fragment(tok: &str) -> bool {
    let bytes = tok.as_bytes();
    if bytes.len() < 2 {
        return false;
    }
    // Only filter pure-lowercase ASCII tokens (never CamelCase, PascalCase, or ALLCAPS).
    if bytes.iter().any(|b| b.is_ascii_uppercase()) {
        return false;
    }
    let is_lower_consonant =
        |b: u8| b.is_ascii_lowercase() && !matches!(b, b'a' | b'e' | b'i' | b'o' | b'u' | b'y');
    if !is_lower_consonant(bytes[0]) || !is_lower_consonant(bytes[1]) {
        return false;
    }

    // Extract the leading lowercase alphabetic segment (e.g. "llm" from "llm-worker").
    let alpha_end = bytes
        .iter()
        .position(|b| !b.is_ascii_lowercase())
        .unwrap_or(bytes.len());
    let lead = &tok[..alpha_end];

    // Known valid lowercase technical acronyms/prefixes that start with double consonants.
    const VALID_LOWERCASE_TECH_PREFIXES: &[&str] = &[
        "cfg", "cli", "cmd", "cpp", "cpu", "css", "csv", "db", "dns", "ffi", "ffmpeg", "ffprobe",
        "fn", "fs", "gcc", "gdb", "ggml", "gguf", "gpu", "grpc", "gtk", "gui", "gz", "hdr", "hmr",
        "html", "http", "https", "js", "json", "jsx", "jwt", "kv", "llama", "llm", "llvm", "lsp",
        "mcp", "md", "ml", "mlx", "mmproj", "mnn", "msg", "mv", "ndk", "nginx", "npm", "npx",
        "nvcc", "nvm", "nvme", "pcm", "pdf", "pkg", "png", "pnpm", "psql", "ptr", "pwsh", "qt",
        "qwen", "rdp", "rgb", "rpc", "rs", "rtc", "rtmp", "rtsp", "scp", "sdk", "sftp", "sh",
        "sha", "smb", "smtp", "sql", "sqlite", "src", "ssd", "sse", "ssh", "ssl", "ssr", "std",
        "str", "svg", "tcp", "tls", "tmp", "tsx", "ttf", "tts", "tty", "txt", "udp", "vlc", "vm",
        "vnc", "vpn", "vpx", "vram", "ws", "wsl", "wss", "xcode", "xdg", "xls", "xlsx", "xml",
        "xxhash", "xz", "yml", "zsh", "zstd",
    ];
    if VALID_LOWERCASE_TECH_PREFIXES.contains(&lead)
        || tok.starts_with("mp3")
        || tok.starts_with("mp4")
        || lead.starts_with("llama")
        || lead.starts_with("ffmpeg")
        || lead.starts_with("ffprobe")
        || lead.starts_with("qwen")
        || lead.starts_with("nginx")
        || lead.starts_with("xcode")
        || lead.starts_with("sqlite")
        || lead.starts_with("zstd")
        || lead.starts_with("xxhash")
    {
        return false;
    }

    // Identical leading double consonants (e.g. tt-, ss-, ll-, rr-, ff-, nn-, mm-, dd-, pp-)
    // in a pure-lowercase token are almost always left-clipped OCR fragments.
    if bytes[0] == bytes[1] {
        return true;
    }

    // Standard English / Pinyin 2-consonant onset clusters.
    const VALID_ONSET_CLUSTERS: &[[u8; 2]] = &[
        *b"bl", *b"br", *b"ch", *b"cl", *b"cr", *b"dr", *b"dw", *b"fl", *b"fr", *b"gh", *b"gl",
        *b"gn", *b"gr", *b"kn", *b"kw", *b"ph", *b"pl", *b"pn", *b"pr", *b"ps", *b"rh", *b"sc",
        *b"sh", *b"sk", *b"sl", *b"sm", *b"sn", *b"sp", *b"sq", *b"st", *b"sw", *b"th", *b"tr",
        *b"ts", *b"tw", *b"wh", *b"wr", *b"zh",
    ];
    !VALID_ONSET_CLUSTERS.contains(&[bytes[0], bytes[1]])
}

fn is_uuid_like(s: &str) -> bool {
    s.len() == 36
        && s.as_bytes()[8] == b'-'
        && s.as_bytes()[13] == b'-'
        && s.as_bytes()[18] == b'-'
        && s.as_bytes()[23] == b'-'
        && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

fn is_hex_hash(s: &str) -> bool {
    s.len() >= 8 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_version_or_timestamp(s: &str) -> bool {
    if (s.starts_with('v') || s.starts_with('V'))
        && s.len() >= 2
        && s.as_bytes()[1].is_ascii_digit()
    {
        return true;
    }
    s.len() >= 10 && s.as_bytes()[0].is_ascii_digit() && s.contains('-')
}

fn extract_bracketed_entities(text: &str) -> Vec<&str> {
    const PAIRS: &[(char, char)] = &[
        ('《', '》'),
        ('【', '】'),
        ('「', '」'),
        ('『', '』'),
        ('[', ']'),
    ];
    let mut out = Vec::new();
    let chars = text.char_indices().peekable();
    for (start_idx, ch) in chars {
        if let Some(&(_, close)) = PAIRS.iter().find(|&&(open, _)| open == ch) {
            let content_start = start_idx + ch.len_utf8();
            if let Some(rel_end) = text[content_start..].find(close) {
                let entity = &text[content_start..content_start + rel_end];
                if !entity.is_empty() {
                    out.push(entity);
                }
            }
        }
    }
    out
}

fn is_cjk(c: char) -> bool {
    ('\u{4E00}'..='\u{9FFF}').contains(&c)
        || ('\u{3400}'..='\u{4DBF}').contains(&c)
        || ('\u{F900}'..='\u{FAFF}').contains(&c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_independent_quotas_and_bounded_chinese_extraction() {
        let input = ScreenVocabInput {
            app_name: Some("Cursor".into()),
            window_title: Some("产品发布群 - Cursor".into()),
            selection_text: Some("张伟团队 sk-proj-SecretKey9988776655443322 需求评审".into()),
            screen_body_text: "\
                Kubernetes GraphQL PostgreSQL TypeScript WebAssembly Cloudflare Prometheus \
                OpenTelemetry ClickHouse FastAPI TailwindCSS Terraform\n\
                UUID 550e8400-e29b-41d4-a716-446655440000 https://api.example.com/v1\n\
                《三体全集》 【架构评审纪要】 「语音流式转写」 『离线推理引擎』 【边缘计算】\n\
                这是一段普通中文屏幕正文绝对不该被全屏切词。"
                .into(),
        };

        let res = extract_screen_hotwords(&input);
        assert_eq!(res.english_terms.len(), MAX_ENGLISH_TERMS);
        assert!(res.chinese_terms.len() <= MAX_CHINESE_TERMS);
        assert!(res.chinese_terms.iter().any(|t| t == "三体全集"));
        assert!(res.chinese_terms.iter().any(|t| t == "产品发布群"));
        assert!(!res.chinese_terms.iter().any(|t| t.contains("普通中文")));
        assert!(!res.all_terms.join(" ").contains("SecretKey"));
        assert!(!res.english_terms.iter().any(|t| t.contains("550e8400")));
    }

    #[test]
    fn filters_ocr_left_edge_garbage_fragments_while_keeping_valid_terms() {
        // Pure-lowercase identical double consonants (clipped left edges)
        for bad in [
            "tting-started",
            "ssword_reset",
            "llback_fn",
            "rrent_dir",
            "ffer-size",
            "nnect-timeout",
            "mmit_sha",
            "ddle_ware",
            "ssion2",
            "tting",
        ] {
            assert!(
                is_ocr_left_edge_fragment(bad),
                "expected `{bad}` to be filtered as OCR left-edge fragment"
            );
        }

        // Pure-lowercase illegal English onset consonant clusters (clipped left edges)
        for bad in [
            "rd-party", "nt-end", "ck-end", "rk-tree", "lt-in", "nd_time", "ng-term", "ct_mode",
            "pt-4o", "mp_dir",
        ] {
            assert!(
                is_ocr_left_edge_fragment(bad),
                "expected `{bad}` to be filtered as OCR left-edge fragment"
            );
        }

        // Valid lowercase tech terms, valid English onsets, y-vowel words, and mixed-case terms
        for good in [
            "llm-worker",
            "gguf-q4",
            "llama-cpp",
            "llvm-cov",
            "ssh-keygen",
            "ssl_verify",
            "tts-engine",
            "ffi-bridge",
            "ffmpeg-cli",
            "mmproj-f16",
            "http-client",
            "grpc-web",
            "mcp-server",
            "mlx-lm",
            "mnn-runtime",
            "pnpm-lock",
            "stream-asr",
            "screen_vocab",
            "transcribe-cpp",
            "swift-ui",
            "chrome-devtools",
            "python-3",
            "sync_worker",
            "votype-core",
            "Qwen3-ASR",
            "TypeScript",
            "LLVM",
            "GGUF",
            "zh-cn",
        ] {
            assert!(
                !is_ocr_left_edge_fragment(good),
                "expected valid term `{good}` NOT to be filtered"
            );
        }

        // End-to-end extraction filters clipped left-edge fragments and respects quotas
        let input = ScreenVocabInput {
            app_name: Some("Zed".into()),
            window_title: Some("语音听写模块 - Zed".into()),
            selection_text: None,
            screen_body_text: "\
                tting-started ssword_reset llback_fn rd-party nt-end ck-end rk-tree nd_time\n\
                llm-worker gguf-q4 transcribe-cpp Qwen3-ASR SenseVoice stream-asr\n\
                《第一项》《第二项》《第三项》《第四项》《第五项》《第六项》《第七项》"
                .into(),
        };
        let res = extract_screen_hotwords(&input);
        assert!(res.english_terms.len() <= MAX_ENGLISH_TERMS);
        assert!(res.chinese_terms.len() <= MAX_CHINESE_TERMS);
        for bad in [
            "tting-started",
            "ssword_reset",
            "llback_fn",
            "rd-party",
            "nt-end",
            "ck-end",
            "rk-tree",
            "nd_time",
        ] {
            assert!(
                !res.english_terms.iter().any(|t| t == bad),
                "fragment `{bad}` leaked into extracted english_terms: {:?}",
                res.english_terms
            );
        }
        for expected in [
            "llm-worker",
            "gguf-q4",
            "transcribe-cpp",
            "Qwen3-ASR",
            "SenseVoice",
            "stream-asr",
        ] {
            assert!(
                res.english_terms.iter().any(|t| t == expected),
                "valid term `{expected}` missing from extracted english_terms: {:?}",
                res.english_terms
            );
        }
    }
}
