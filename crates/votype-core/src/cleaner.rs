//! Unified LLM output sanitizer: strips `<think>` blocks, SayIt-Polish intent
//! tags (`<dictate>`, `<edit>`, `<translate>`, `<define>`, `<ask>`), and stray
//! leading punctuation while preserving technical tokens like `.env` or `!important`.

const INTENT_TAGS: &[&str] = &[
    "<dictate>",
    "</dictate>",
    "<edit>",
    "</edit>",
    "<translate>",
    "</translate>",
    "<define>",
    "</define>",
    "<ask>",
    "</ask>",
];

/// Cleans model output tags (`<think>`, `<dictate>`, `<edit>`, `<translate>`, `<define>`, `<ask>`).
pub fn clean_model_output(raw: &str) -> String {
    let mut text = raw.to_string();

    // 1. Strip paired <think>...</think> blocks (case-insensitive)
    loop {
        let lower = text.to_ascii_lowercase();
        if let Some(start) = lower.find("<think>") {
            if let Some(rel_end) = lower[start + 7..].find("</think>") {
                let end = start + 7 + rel_end + 8;
                text.replace_range(start..end, "");
                continue;
            } else {
                // Unclosed <think> block at tail
                text.truncate(start);
                break;
            }
        }
        break;
    }

    // 2. Strip any prefilled `<think>` reasoning block ending in `</think>`
    //    (happens when prompt prefilled `<think>\n` so the model outputs reasoning + `</think>\n<edit>...`)
    if let Some(pos) = text.to_ascii_lowercase().rfind("</think>") {
        text.drain(..pos + 8);
    }

    // 3. Repeatedly strip outer intent tags
    loop {
        let trimmed = text.trim();
        let lower = trimmed.to_ascii_lowercase();
        let mut next: Option<String> = None;

        for tag in INTENT_TAGS {
            if lower.starts_with(tag) {
                next = Some(trimmed[tag.len()..].to_string());
                break;
            }
            if lower.ends_with(tag) {
                next = Some(trimmed[..trimmed.len() - tag.len()].to_string());
                break;
            }
        }

        if let Some(updated) = next {
            text = updated;
        } else {
            text = trimmed.to_string();
            break;
        }
    }

    // 4. Strip any remaining inline intent tags or leaked chat delimiters
    for tag in INTENT_TAGS {
        if text.to_ascii_lowercase().contains(tag) {
            text = remove_ascii_tag_case_insensitive(&text, tag);
        }
    }
    for delim in [
        "<|im_end|>",
        "<|im_start|>",
        "<|endoftext|>",
        "<改写指令>",
        "</改写指令>",
        "<选中文本>",
        "</选中文本>",
    ] {
        if text.contains(delim) {
            text = text.replace(delim, "");
        }
    }

    // 5. Strip wrapping Markdown code fences (```lang\n...\n```) or bare fence artifacts
    text = strip_markdown_code_fences(&text);

    // 6. Strip stray unclosed leading `<` left when a fine-tuned model emits a partial intent tag
    //    (e.g. `<它只是把我说过的话...`) while preserving valid HTML/XML tags or math like `< 10` / `<=`.
    let trimmed = text.trim();
    if let Some(after_lt) = trimmed.strip_prefix('<') {
        let first_after = after_lt.chars().next();
        let looks_like_stray_tag_prefix = first_after.is_some_and(|c| {
            !c.is_whitespace() && !matches!(c, '=' | '<' | '/' | '!') && !after_lt.contains('>')
        });
        if looks_like_stray_tag_prefix {
            text = after_lt.to_string();
        }
    }

    strip_leading_stray_punctuation(text.trim())
}

/// Strips outer Markdown triple-backtick fences (and lone ``` lines) that small
/// LLMs occasionally emit around polished text.
fn strip_markdown_code_fences(input: &str) -> String {
    let mut s = input.trim();

    // Exact bare fence (e.g., "```" or "```text") -> empty
    if s.starts_with("```") && !s.contains('\n') {
        let rest = s.trim_start_matches('`').trim();
        let after_close = rest.trim_end_matches('`').trim();
        if rest.is_empty()
            || after_close.is_empty()
            || matches!(
                rest.to_ascii_lowercase().as_str(),
                "text" | "txt" | "markdown" | "md" | "plain" | "plaintext"
            )
        {
            return String::new();
        }
    }

    // Strip opening fence line (e.g., "```\n" or "```markdown\n")
    if let Some(after_ticks) = s.strip_prefix("```") {
        if let Some(nl) = after_ticks.find('\n') {
            let lang = after_ticks[..nl].trim();
            if lang.len() <= 24
                && lang
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '.'))
            {
                s = after_ticks[nl + 1..].trim_start();
            }
        }
    }

    // Strip closing fence line at tail
    if let Some(before) = s.strip_suffix("```") {
        s = before.trim_end();
    }

    // Strip stray leading/trailing bare backtick fences
    if s == "```" {
        return String::new();
    }

    s.to_string()
}

/// Validates and cleans a dictation-polish LLM output against the raw ASR transcript.
/// Returns `None` when the model produced a degenerate/corrupted response (empty,
/// bare fences, leaked system prompt, or extreme truncation) so callers can safely
/// fall back to the accurate ASR text.
pub fn sanitize_polish_candidate(raw_asr: &str, llm_output: &str) -> Option<String> {
    let cleaned = clean_model_output(llm_output);
    let cleaned_non_ws = cleaned.chars().filter(|c| !c.is_whitespace()).count();
    if cleaned_non_ws == 0 || !cleaned.chars().any(|c| c.is_alphanumeric()) {
        return None;
    }

    // Reject obvious system-prompt echoing from small local models
    const PROMPT_LEAK_MARKERS: &[&str] = &[
        "## 角色",
        "## 核心原则",
        "## 处理规则",
        "# ASR 语音转录",
        "你是中文语音听写润色助手",
        "严禁包含任何解释说明",
    ];
    if PROMPT_LEAK_MARKERS.iter().any(|m| cleaned.contains(m)) {
        return None;
    }

    // Reject catastrophic collapse (e.g., 18-char ASR turned into 1-3 stray chars)
    let raw_non_ws = raw_asr.chars().filter(|c| !c.is_whitespace()).count();
    if raw_non_ws >= 8 && cleaned_non_ws < 3 {
        return None;
    }
    if raw_non_ws >= 16 && cleaned_non_ws * 5 < raw_non_ws {
        return None;
    }

    Some(cleaned)
}

fn remove_ascii_tag_case_insensitive(input: &str, tag_lower: &str) -> String {
    let mut out = input.to_string();
    loop {
        let lower = out.to_ascii_lowercase();
        let Some(pos) = lower.find(tag_lower) else {
            break;
        };
        out.replace_range(pos..pos + tag_lower.len(), "");
    }
    out
}

/// Removes stray leading punctuation left after filler-word deletion while keeping
/// intentional tokens like `.env`, `!important`, `:)`, or `#1`.
pub fn strip_leading_stray_punctuation(input: &str) -> String {
    let mut s = input.trim();
    while let Some(first) = s.chars().next() {
        if matches!(first, '，' | '。' | '、' | '；' | '：' | '！' | '？') {
            s = s[first.len_utf8()..].trim_start();
            continue;
        }
        if matches!(first, ',' | '.' | ';' | ':' | '!' | '?') {
            let rest = &s[first.len_utf8()..];
            let next_is_sep_or_end = rest.is_empty()
                || rest
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_whitespace() || matches!(c, ',' | '.' | ';' | '!' | '?'));
            if next_is_sep_or_end {
                s = rest.trim_start();
                continue;
            }
        }
        break;
    }
    s.to_string()
}

/// Structured diagnostic reason returned when local ASR output is detected as
/// echoing the injected vocabulary list or rolling context prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptEchoReason {
    /// ASR output dumped terms from the injected vocabulary/hotword list.
    VocabularyEcho {
        matched_terms: usize,
        coverage_pct: u8,
        rule: &'static str,
    },
    /// ASR output echoed a contiguous span from the rolling context prompt.
    RollingContextEcho {
        lcs_chars: usize,
        output_chars: usize,
    },
}

impl std::fmt::Display for PromptEchoReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::VocabularyEcho {
                matched_terms,
                coverage_pct,
                rule,
            } => write!(
                f,
                "vocabulary_echo(rule={rule}, matched_terms={matched_terms}, coverage={coverage_pct}%)"
            ),
            Self::RollingContextEcho {
                lcs_chars,
                output_chars,
            } => write!(
                f,
                "rolling_context_echo(lcs_chars={lcs_chars}, output_chars={output_chars})"
            ),
        }
    }
}

/// Detects ASR prompt and vocabulary echo hallucinations using two heuristic gates:
///
/// 1. **Vocabulary echo**:
///    - Almost all tokens in `output` come from `vocabulary` (`>= 3` matched tokens
///      covering `>= 80%` of tokens & `>= 75%` of chars, or unspaced vocab dump with
///      `>= 3` hits covering `>= 90%` and `<= 2` non-vocab chars), OR
///    - `>= 4` strictly-ordered vocabulary hits covering `>= 75%` of cleaned output, OR
///    - Local high-density ordered dump: `>= 5` consecutive strictly-ordered vocabulary
///      hits with `<= 2` non-vocab content chars in between (resilient to trailing dilution).
/// 2. **Rolling-context echo**:
///    - Strip whitespace & punctuation from both `output` and `rolling_context` and
///      compute their longest common substring (LCS): trigger if `LCS >= 18` chars,
///      OR `LCS >= 12` chars AND `LCS >= 50%` of cleaned output.
pub fn detect_prompt_echo(
    output: &str,
    vocabulary: &[String],
    rolling_context: &str,
) -> Option<PromptEchoReason> {
    let clean_out = normalize_echo_text(output);
    let out_chars: Vec<char> = clean_out.chars().collect();
    if out_chars.is_empty() {
        return None;
    }

    if let Some(reason) = detect_vocabulary_echo(output, &clean_out, &out_chars, vocabulary) {
        return Some(reason);
    }

    if !rolling_context.trim().is_empty() {
        let clean_ctx: Vec<char> = normalize_echo_text(rolling_context).chars().collect();
        if !clean_ctx.is_empty() {
            let lcs = longest_common_substring_len(&out_chars, &clean_ctx);
            let out_len = out_chars.len();
            if lcs >= 18 || (lcs >= 12 && lcs * 2 >= out_len) {
                return Some(PromptEchoReason::RollingContextEcho {
                    lcs_chars: lcs,
                    output_chars: out_len,
                });
            }
        }
    }

    None
}

/// Truncates `text` to the trailing `max_chars` window for rolling ASR context,
/// aligning the start to the first clause punctuation boundary within the first
/// 20 characters of the window whenever the remaining length is at least half
/// the window (`>= max_chars / 2`) to avoid split-word starts.
pub fn truncate_rolling_context_at_clause(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if max_chars == 0 || trimmed.is_empty() {
        return String::new();
    }

    let char_indices: Vec<(usize, char)> = trimmed.char_indices().collect();
    let total = char_indices.len();
    if total <= max_chars {
        return trimmed.to_string();
    }

    let start_byte = char_indices[total - max_chars].0;
    let tail = &trimmed[start_byte..];
    let tail_chars: Vec<(usize, char)> = tail.char_indices().collect();
    let scan_limit = 20.min(tail_chars.len());
    let min_remaining = max_chars / 2;

    for i in 0..scan_limit {
        let (byte_pos, ch) = tail_chars[i];
        let prev = if i > 0 {
            Some(tail_chars[i - 1].1)
        } else {
            None
        };
        let next = tail_chars.get(i + 1).map(|&(_, c)| c);
        if is_clause_boundary_punct(ch, prev, next) {
            let after_byte = byte_pos + ch.len_utf8();
            let candidate = tail[after_byte..].trim_start();
            if !candidate.is_empty() && candidate.chars().count() >= min_remaining {
                return candidate.to_string();
            }
        }
    }

    tail.trim_start().to_string()
}

fn is_clause_boundary_punct(ch: char, prev: Option<char>, next: Option<char>) -> bool {
    match ch {
        '。' | '！' | '？' | '，' | '；' | '：' | '、' | '\n' | '!' | '?' | ';' => true,
        ',' => {
            // Do not split inside formatted numbers such as "1,000"
            !(prev.is_some_and(|p| p.is_ascii_digit()) && next.is_some_and(|n| n.is_ascii_digit()))
        }
        '.' | ':' => {
            // Avoid splitting inside technical identifiers/decimals like "v1.2", "main.rs", "12:30"
            match next {
                None => true,
                Some(n) => n.is_whitespace() || !n.is_ascii_alphanumeric(),
            }
        }
        _ => false,
    }
}

fn normalize_echo_text(input: &str) -> String {
    input
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn detect_vocabulary_echo(
    raw_output: &str,
    clean_out: &str,
    out_chars: &[char],
    vocabulary: &[String],
) -> Option<PromptEchoReason> {
    if vocabulary.is_empty() || out_chars.is_empty() {
        return None;
    }

    // Deduplicate normalized vocabulary entries while preserving prompt order.
    let mut vocab_entries: Vec<(usize, String, usize)> = Vec::new();
    let mut vocab_set = std::collections::HashSet::new();
    for term in vocabulary {
        let norm = normalize_echo_text(term);
        let char_len = norm.chars().count();
        if char_len < 2 {
            continue;
        }
        if vocab_set.insert(norm.clone()) {
            let order_idx = vocab_entries.len();
            vocab_entries.push((order_idx, norm, char_len));
        }
    }
    if vocab_entries.is_empty() {
        return None;
    }

    let out_len = out_chars.len();

    // Rule 1a: Almost all separated tokens in `raw_output` come from `vocabulary`.
    let tokens: Vec<String> = raw_output
        .split(|c: char| !c.is_alphanumeric() && !matches!(c, '-' | '_' | '+'))
        .map(normalize_echo_text)
        .filter(|t| !t.is_empty())
        .collect();
    let total_tokens = tokens.len();
    if total_tokens >= 3 {
        let mut matched_tokens = 0usize;
        let mut matched_token_chars = 0usize;
        for tok in &tokens {
            if vocab_set.contains(tok) {
                matched_tokens += 1;
                matched_token_chars += tok.chars().count();
            }
        }
        if matched_tokens >= 3
            && matched_tokens * 5 >= total_tokens * 4
            && matched_token_chars * 4 >= out_len * 3
        {
            let coverage_pct = ((matched_token_chars * 100) / out_len).min(100) as u8;
            return Some(PromptEchoReason::VocabularyEcho {
                matched_terms: matched_tokens,
                coverage_pct,
                rule: "all_tokens_vocab",
            });
        }
    }

    // Build byte-to-char offset table for `clean_out` so substring matches map to exact char spans.
    let mut byte_to_char = vec![0usize; clean_out.len() + 1];
    for (ci, (bi, ch)) in clean_out.char_indices().enumerate() {
        byte_to_char[bi] = ci;
        byte_to_char[bi + ch.len_utf8()] = ci + 1;
    }

    #[derive(Clone, Copy)]
    struct VocabHit {
        start: usize,
        end: usize,
        vocab_idx: usize,
    }

    let mut hits: Vec<VocabHit> = Vec::new();
    for &(vocab_idx, ref norm, char_len) in &vocab_entries {
        let mut search_start = 0usize;
        while let Some(rel) = clean_out[search_start..].find(norm.as_str()) {
            let match_byte = search_start + rel;
            let start_char = byte_to_char[match_byte];
            hits.push(VocabHit {
                start: start_char,
                end: start_char + char_len,
                vocab_idx,
            });
            // Advance by one char to allow overlapping candidates to be resolved by DP.
            if let Some(ch) = clean_out[match_byte..].chars().next() {
                search_start = match_byte + ch.len_utf8();
            } else {
                break;
            }
            if hits.len() >= 512 {
                break;
            }
        }
        if hits.len() >= 512 {
            break;
        }
    }

    if hits.is_empty() {
        return None;
    }

    // Rule 1b: Contiguous/unspaced vocabulary dump (e.g. CJK terms without delimiters)
    // where greedy longest-first non-overlapping matching covers >= 90% with <= 2 stray chars.
    {
        let mut by_pos = hits.clone();
        by_pos.sort_by(|a, b| {
            a.start
                .cmp(&b.start)
                .then_with(|| (b.end - b.start).cmp(&(a.end - a.start)))
        });
        let mut cursor = 0usize;
        let mut greedy_hits = 0usize;
        let mut greedy_covered = 0usize;
        for h in &by_pos {
            if h.start >= cursor {
                greedy_hits += 1;
                greedy_covered += h.end - h.start;
                cursor = h.end;
            }
        }
        if greedy_hits >= 3
            && greedy_covered * 10 >= out_len * 9
            && out_len.saturating_sub(greedy_covered) <= 2
        {
            let coverage_pct = ((greedy_covered * 100) / out_len).min(100) as u8;
            return Some(PromptEchoReason::VocabularyEcho {
                matched_terms: greedy_hits,
                coverage_pct,
                rule: "all_tokens_vocab",
            });
        }
    }

    // Sort hits by (start, end, vocab_idx) for ordered chain DPs (Rules 2 & 3).
    hits.sort_by_key(|h| (h.start, h.end, h.vocab_idx));
    let n = hits.len();

    // Rule 2: >= 4 strictly-ordered non-overlapping vocab hits covering >= 75% of cleaned output.
    // dp_cov[j][k] = (max_covered_chars, hit_count) for chain ending at hit j with
    // k = 0 => 1 hit, k = 1 => 2 hits, k = 2 => 3 hits, k = 3 => >= 4 hits.
    let mut dp_cov = vec![[(0usize, 0usize); 4]; n];
    let mut best_ordered_cov = (0usize, 0usize);

    // Rule 3: Local high-density ordered dump: >= 5 consecutive strictly-ordered vocab hits
    // with <= 2 non-vocab content chars between each adjacent pair (resilient to trailing dilution).
    let mut dense_chain = vec![(1usize, 0usize); n]; // (chain_hits, covered_chars)
    let mut best_dense = (0usize, 0usize);

    for j in 0..n {
        let len_j = hits[j].end - hits[j].start;
        dp_cov[j][0] = (len_j, 1);
        dense_chain[j] = (1, len_j);

        for i in 0..j {
            if hits[i].end <= hits[j].start && hits[i].vocab_idx < hits[j].vocab_idx {
                // Transitions for Rule 2
                for prev_k in 0..4 {
                    let (prev_cov, prev_cnt) = dp_cov[i][prev_k];
                    if prev_cnt == 0 {
                        continue;
                    }
                    let next_k = (prev_k + 1).min(3);
                    let cand = (prev_cov + len_j, prev_cnt + 1);
                    if cand.0 > dp_cov[j][next_k].0
                        || (cand.0 == dp_cov[j][next_k].0 && cand.1 > dp_cov[j][next_k].1)
                    {
                        dp_cov[j][next_k] = cand;
                    }
                }

                // Transition for Rule 3 (gap <= 2 non-vocab chars between adjacent ordered hits)
                let gap = hits[j].start - hits[i].end;
                if gap <= 2 {
                    let cand = (dense_chain[i].0 + 1, dense_chain[i].1 + len_j);
                    if cand.0 > dense_chain[j].0
                        || (cand.0 == dense_chain[j].0 && cand.1 > dense_chain[j].1)
                    {
                        dense_chain[j] = cand;
                    }
                }
            }
        }

        if dp_cov[j][3].0 > best_ordered_cov.0 {
            best_ordered_cov = dp_cov[j][3];
        }
        if dense_chain[j].0 > best_dense.0
            || (dense_chain[j].0 == best_dense.0 && dense_chain[j].1 > best_dense.1)
        {
            best_dense = dense_chain[j];
        }
    }

    if best_ordered_cov.1 >= 4 && best_ordered_cov.0 * 4 >= out_len * 3 {
        let coverage_pct = ((best_ordered_cov.0 * 100) / out_len).min(100) as u8;
        return Some(PromptEchoReason::VocabularyEcho {
            matched_terms: best_ordered_cov.1,
            coverage_pct,
            rule: "ordered_coverage",
        });
    }

    if best_dense.0 >= 5 {
        let coverage_pct = ((best_dense.1 * 100) / out_len).min(100) as u8;
        return Some(PromptEchoReason::VocabularyEcho {
            matched_terms: best_dense.0,
            coverage_pct,
            rule: "local_ordered_dump",
        });
    }

    None
}

fn longest_common_substring_len(a: &[char], b: &[char]) -> usize {
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    let (rows, cols) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    let mut prev = vec![0usize; cols.len() + 1];
    let mut curr = vec![0usize; cols.len() + 1];
    let mut best = 0usize;

    for &rc in rows {
        curr[0] = 0;
        for (j, &cc) in cols.iter().enumerate() {
            if rc == cc {
                let v = prev[j] + 1;
                curr[j + 1] = v;
                if v > best {
                    best = v;
                }
            } else {
                curr[j + 1] = 0;
            }
        }
        std::mem::swap(&mut prev, &mut curr);
    }

    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_think_and_all_intent_tags() {
        assert_eq!(
            clean_model_output("<think>reasoning</think>\n<dictate>你好世界。</dictate>"),
            "你好世界。"
        );
        assert_eq!(
            clean_model_output("  </think>\n<edit>Refined text</edit>"),
            "Refined text"
        );
        assert_eq!(
            clean_model_output(
                "选中中文段落要求翻译，译为目标语言。\n</think>\n<translate>We'll discuss the new architecture."
            ),
            "We'll discuss the new architecture."
        );
        assert_eq!(
            clean_model_output("<它只是把我说过的话加上尖括号。"),
            "它只是把我说过的话加上尖括号。"
        );
        assert_eq!(clean_model_output("< 100 ms"), "< 100 ms");
        assert_eq!(
            clean_model_output("<translate>Hello world</translate>"),
            "Hello world"
        );
        assert_eq!(clean_model_output("<define>Rust 宏</define>"), "Rust 宏");
        assert_eq!(clean_model_output("<ask>答案是 42</ask>"), "答案是 42");
    }

    #[test]
    fn strips_stray_punctuation_but_keeps_technical_tokens() {
        assert_eq!(clean_model_output("，今天下午开会"), "今天下午开会");
        assert_eq!(clean_model_output(", start now"), "start now");
        assert_eq!(clean_model_output(".env 文件"), ".env 文件");
        assert_eq!(clean_model_output("!important rule"), "!important rule");
        assert_eq!(clean_model_output(":) ok"), ":) ok");
    }

    #[test]
    fn strips_markdown_code_fences_and_rejects_degenerate_polish() {
        assert_eq!(clean_model_output("```"), "");
        assert_eq!(clean_model_output("```text"), "");
        assert_eq!(
            clean_model_output("```\n我们需要细致地优化一下界面细节。\n```"),
            "我们需要细致地优化一下界面细节。"
        );
        assert_eq!(
            sanitize_polish_candidate("我们按ESC之后，没有立刻的退出当前这个模式。", "```"),
            None
        );
        assert_eq!(
            sanitize_polish_candidate(
                "我们按ESC之后，没有立刻的退出当前这个模式。",
                "# ASR 语音转录文本\n## 角色\n你是一位专家"
            ),
            None
        );
        assert_eq!(
            sanitize_polish_candidate(
                "我们按ESC之后，没有立刻的退出当前这个模式。",
                "```\n我们按 Esc 之后，没有立刻退出当前模式。\n```"
            ),
            Some("我们按 Esc 之后，没有立刻退出当前模式。".to_string())
        );
    }

    fn sample_vocab() -> Vec<String> {
        vec![
            "Votype".into(),
            "SenseVoice".into(),
            "Qwen3-ASR".into(),
            "Whisper".into(),
            "Rust".into(),
            "Tauri".into(),
            "Metal".into(),
            "GGUF".into(),
            "Kubernetes".into(),
            "PostgreSQL".into(),
        ]
    }

    #[test]
    fn detect_prompt_echo_allows_normal_speech() {
        let vocab = sample_vocab();
        let rolling = "今天下午三点在会议室讨论一下下个季度的架构演进方案。";

        // Normal speech mentioning several vocabulary words naturally
        assert_eq!(
            detect_prompt_echo(
                "我们在 Votype 里用 Rust 和 Tauri 跑 SenseVoice 模型，整体延迟还不错。",
                &vocab,
                rolling
            ),
            None
        );

        // Dictating a single vocabulary term must NOT trigger
        assert_eq!(detect_prompt_echo("Kubernetes", &vocab, rolling), None);

        // Dictating two vocabulary terms (e.g. search query) must NOT trigger
        assert_eq!(detect_prompt_echo("Rust Tauri", &vocab, rolling), None);

        // Short overlap (< 12 chars) with rolling context must NOT trigger
        assert_eq!(
            detect_prompt_echo("今天下午三点我们再核对一下细节", &vocab, rolling),
            None
        );

        // 12-char overlap that is < 50% of cleaned output (12 / 25 = 48%) must NOT trigger
        assert_eq!(
            detect_prompt_echo(
                "关于架构演进方案这件事，我觉得还得把具体排期、验收标准和测试计划都补全一下。",
                &vocab,
                "关于架构演进方案这件事我们可以再看看"
            ),
            None
        );
    }

    #[test]
    fn detect_prompt_echo_catches_all_tokens_vocab_dump() {
        let vocab = sample_vocab();

        // Out-of-order short list where all tokens are from vocabulary
        let reason = detect_prompt_echo("Qwen3-ASR, Votype, SenseVoice", &vocab, "");
        assert!(matches!(
            reason,
            Some(PromptEchoReason::VocabularyEcho {
                rule: "all_tokens_vocab",
                matched_terms: 3,
                ..
            })
        ));

        // Unspaced CJK vocabulary dump
        let cjk_vocab: Vec<String> = vec![
            "三体全集".into(),
            "架构评审纪要".into(),
            "语音流式转写".into(),
            "离线推理引擎".into(),
        ];
        let reason = detect_prompt_echo("架构评审纪要三体全集语音流式转写", &cjk_vocab, "");
        assert!(matches!(
            reason,
            Some(PromptEchoReason::VocabularyEcho {
                rule: "all_tokens_vocab",
                ..
            })
        ));
    }

    #[test]
    fn detect_prompt_echo_catches_ordered_coverage_vocab_dump() {
        let vocab = sample_vocab();

        // >= 4 ordered vocab hits covering >= 75% of cleaned output, with non-vocab filler tokens
        // so Rule 1 (all tokens vocab) does not fire first.
        let output = "请用 Votype 以及 SenseVoice 还有 Qwen3-ASR 加上 Whisper";
        let reason = detect_prompt_echo(output, &vocab, "");
        assert!(matches!(
            reason,
            Some(PromptEchoReason::VocabularyEcho {
                rule: "ordered_coverage",
                matched_terms: 4,
                coverage_pct,
            }) if coverage_pct >= 75
        ));
    }

    #[test]
    fn detect_prompt_echo_catches_local_ordered_dump_despite_trailing_dilution() {
        let vocab = sample_vocab();

        // 5 consecutive ordered vocab hits (<=2 non-vocab chars between adjacent hits) followed by
        // a long normal sentence that dilutes overall coverage well below 75%.
        let output = "Votype、SenseVoice、Qwen3-ASR、Whisper、Rust，然后我想说今天下午三点在大会议室一起讨论一下这个季度的产品规划和上线节奏安排。";
        let reason = detect_prompt_echo(output, &vocab, "");
        assert!(matches!(
            reason,
            Some(PromptEchoReason::VocabularyEcho {
                rule: "local_ordered_dump",
                matched_terms,
                ..
            }) if matched_terms >= 5
        ));

        // Even with 1-2 non-vocab chars between consecutive ordered terms
        let spaced_dump = "Votype和SenseVoice的Qwen3-ASR跟Whisper用Rust，接下来我们聊聊完全无关的日常安排和明天上午的客户拜访流程细节。";
        let reason = detect_prompt_echo(spaced_dump, &vocab, "");
        assert!(matches!(
            reason,
            Some(PromptEchoReason::VocabularyEcho {
                rule: "local_ordered_dump",
                matched_terms,
                ..
            }) if matched_terms >= 5
        ));
    }

    #[test]
    fn detect_prompt_echo_catches_rolling_context_lcs_rules() {
        let vocab = sample_vocab();
        let rolling =
            "我们先确认一下这个项目的接口规范，然后把离线语音转写的延迟压到两百毫秒以内。";

        // Rule A: LCS >= 18 chars (even with different punctuation and extra text)
        let echoed_long = "我们先确认一下这个项目的接口规范然后把离线语音转写，另外明天上午十点记得发邮件通知所有人。";
        let reason = detect_prompt_echo(echoed_long, &vocab, rolling);
        assert!(matches!(
            reason,
            Some(PromptEchoReason::RollingContextEcho { lcs_chars, .. }) if lcs_chars >= 18
        ));

        // Rule B: 12 <= LCS < 18 AND LCS >= 50% of cleaned output
        // "离线语音转写的延迟压到两百" = 13 chars; output cleaned = 15 chars -> 13/15 >= 50%
        let echoed_half = "把离线语音转写的延迟压到两百，好。";
        let reason = detect_prompt_echo(echoed_half, &vocab, rolling);
        assert!(matches!(
            reason,
            Some(PromptEchoReason::RollingContextEcho {
                lcs_chars,
                output_chars,
            }) if (12..18).contains(&lcs_chars) && lcs_chars * 2 >= output_chars
        ));

        // English punctuation/case differences should still match after stripping
        let rolling_en = "Hello, world! We are testing rolling context echo detection.";
        let echoed_en = "hello world we are testing rolling";
        let reason = detect_prompt_echo(echoed_en, &[], rolling_en);
        assert!(matches!(
            reason,
            Some(PromptEchoReason::RollingContextEcho { lcs_chars, .. }) if lcs_chars >= 18
        ));
    }

    #[test]
    fn truncate_rolling_context_aligns_to_clause_boundary() {
        // Short text stays untouched (trimmed)
        assert_eq!(
            truncate_rolling_context_at_clause("  短文本无需截断。 ", 40),
            "短文本无需截断。"
        );

        // Punctuation within first 20 chars of tail window AND remaining >= half window
        let text = "前面是很长很长的一段历史背景介绍。中间半截话，后面才是真正需要保留给模型参考的完整上下文句子。";
        let truncated = truncate_rolling_context_at_clause(text, 30);
        assert_eq!(
            truncated,
            "后面才是真正需要保留给模型参考的完整上下文句子。"
        );
        assert!(truncated.chars().count() >= 15);
        assert!(truncated.chars().count() <= 30);

        // If punctuation would leave < half window, do NOT snap past it
        let late_punct = "甲乙丙丁戊己庚辛壬癸子丑寅卯辰巳午未申酉戌亥。尾巴";
        let truncated = truncate_rolling_context_at_clause(late_punct, 20);
        assert_eq!(truncated.chars().count(), 20);
        assert!(truncated.ends_with("。尾巴"));

        // English decimal/filename dot inside first 20 chars should not break mid-token,
        // while real sentence punctuation followed by space does align cleanly.
        let en = "Prefix words before window. v1.2 release. Keep this complete sentence intact for context.";
        let truncated = truncate_rolling_context_at_clause(en, 62);
        assert_eq!(truncated, "Keep this complete sentence intact for context.");

        // Zero max_chars -> empty
        assert_eq!(truncate_rolling_context_at_clause(text, 0), "");
    }
}
