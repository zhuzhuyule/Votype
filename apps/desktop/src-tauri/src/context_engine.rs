//! Screen context, selection capture, dynamic screen hotwords,
//! post-insert edit learning, and per-app prompt/rule routing.

use std::sync::Arc;
use std::time::Duration;
use votype_core::db::Database;
use votype_core::learning::{
    app_scope_key, build_prompt_preference_context, record_correction_sample_detailed,
    synthesize_preference_profile_if_ready,
};
use votype_core::redact::redact_sensitive_text;
use votype_core::screen_vocab::{extract_screen_hotwords, ScreenVocabInput, ScreenVocabResult};
use votype_core::settings::{AppSettings, PerAppRule, PromptSkill};

#[cfg(target_os = "macos")]
use votype_core::paste::{macos::MacOsPasteBackend, PasteBackend};

#[derive(Debug, Clone, Default)]
pub struct ScreenContextSnapshot {
    pub app_name: String,
    pub window_title: Option<String>,
    pub selected_text: Option<String>,
    pub focused_body: String,
    pub hotwords: ScreenVocabResult,
}

impl ScreenContextSnapshot {
    /// Returns non-empty trimmed selection text if and only if actual non-whitespace
    /// text is selected. Never treats non-empty `focused_body` or `window_title` as selection.
    pub fn non_empty_selected_text(&self) -> Option<&str> {
        self.selected_text
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    /// Strict selection gate: true only when actual non-whitespace selected text exists.
    pub fn has_selected_text(&self) -> bool {
        self.non_empty_selected_text().is_some()
    }
}

#[derive(Debug, Clone)]
pub struct EffectivePromptPolicy {
    pub prompt_id: String,
    pub base_prompt: String,
    pub review_policy: String,
    pub translate_to_english: bool,
    pub disable_selection_clipboard_fallback: bool,
    pub matched_rule_name: Option<String>,
}

/// Resolves the effective prompt skill, translation mode, and review popup policy
/// for the active foreground application and optional window title.
pub fn resolve_app_prompt_policy(
    settings: &AppSettings,
    app_name: &str,
    window_title: Option<&str>,
) -> EffectivePromptPolicy {
    let app_lower = app_name.trim().to_ascii_lowercase();
    let matched_rule: Option<&PerAppRule> = if app_lower.is_empty() {
        None
    } else {
        settings.per_app_rules.iter().find(|r| {
            r.apps.iter().any(|a| {
                let candidate = a.trim().to_ascii_lowercase();
                !candidate.is_empty()
                    && (candidate == app_lower
                        || app_lower.contains(&candidate)
                        || candidate.contains(&app_lower))
            })
        })
    };

    let mut prompt_id = matched_rule
        .and_then(|r| r.prompt_id.clone())
        .or_else(|| settings.active_prompt_id.clone())
        .unwrap_or_else(|| "default_polish".into());
    let mut review_policy = matched_rule
        .map(|r| r.review_policy.clone())
        .unwrap_or_else(|| "never".into());

    // Optional fine-grained window title sub-rule override
    if let (Some(rule), Some(title)) = (matched_rule, window_title) {
        let title_lower = title.to_ascii_lowercase();
        for tr in &rule.title_rules {
            let pat = tr.pattern.trim().to_ascii_lowercase();
            if !pat.is_empty() && title_lower.contains(&pat) {
                review_policy = tr.review_policy.clone();
                if let Some(ref pid) = tr.prompt_id {
                    prompt_id = pid.clone();
                }
                break;
            }
        }
    }

    let skill: Option<&PromptSkill> = settings
        .prompts
        .iter()
        .find(|p| p.enabled && p.id == prompt_id)
        .or_else(|| settings.prompts.iter().find(|p| p.enabled));

    let base_prompt = skill
        .map(|s| s.prompt.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            "你是精准的中文语音听写润色助手：1) 删除口语填充词与卡壳重复（如「嗯」「呃」「这个」「那个」「然后」「就是」「的话」）；2) 修正明显的语音同音错字与中英文大小写（如 HTML、API、URL、GitHub），中英文间加空格；3) 补全准确标点并清理重复标点；4) 必须完整保留原文每一句话的核心意思，严禁遗漏结尾或删减要点。"
                .into()
        });

    EffectivePromptPolicy {
        prompt_id,
        base_prompt,
        review_policy,
        translate_to_english: matched_rule
            .map(|r| r.translate_to_english)
            .unwrap_or(false),
        disable_selection_clipboard_fallback: matched_rule
            .map(|r| r.disable_selection_clipboard_fallback)
            .unwrap_or(false),
        matched_rule_name: matched_rule.map(|r| r.name.clone()),
    }
}

/// Selects a compact, plain-text prompt for small local GGUF models (e.g. SayIt-Polish 1.7B/4B)
/// so long cloud-oriented Markdown prompts (with `##`, backticks, or "Markdown 代码块" negative
/// instructions) never cause fence hallucinations or system-prompt echoing.
fn resolve_local_small_model_base_prompt(policy: &EffectivePromptPolicy) -> String {
    let id_lower = policy.prompt_id.to_ascii_lowercase();
    let base = policy.base_prompt.trim();

    if policy.translate_to_english
        || id_lower.contains("翻译")
        || id_lower.contains("口语英文")
        || id_lower.contains("translate")
    {
        return "你是专业语音翻译助手。请先清理口癖与重复词，再准确翻译为自然地道的英文，仅输出最终译文纯文本。".into();
    }

    if id_lower.contains("总结") || id_lower.contains("memo") || id_lower.contains("summary") {
        return "你是中文语音要点整理助手。请去除口语废话，提炼核心要点并输出简洁清晰的纯文本。"
            .into();
    }

    // Keep short, plain-text user prompts intact (e.g. `default_polish`).
    let has_heavy_markdown = base.contains("\n#")
        || base.starts_with('#')
        || base.contains("```")
        || base.contains("Markdown")
        || base.contains("markdown");
    if !base.is_empty() && base.chars().count() <= 160 && !has_heavy_markdown {
        return base.to_string();
    }

    "你是中文语音听写润色助手。请删除口语填充词和卡壳重复，修正明显同音错字与中英文术语大小写，补全准确标点，完整保留原文全部意思，直接输出润色后的纯文本。".into()
}

/// Assembles the enriched polish system prompt combining:
/// - Active per-app / custom prompt
/// - User hotword glossary + dynamic screen hotwords (10 EN + 6 ZH)
/// - Active confirmed preference profile + learned correction rules
///
/// When `for_local_small_model` is true (SayIt-Polish 1.7B/4B local GGUF), distills
/// oversized Markdown cloud prompts into compact plain-text instructions and bounds
/// glossary size so small local weights stay fast and never hallucinate code fences.
pub fn build_enriched_system_prompt(
    policy: &EffectivePromptPolicy,
    db: &Database,
    app_name: &str,
    screen_vocab: Option<&ScreenVocabResult>,
    include_learning: bool,
    for_local_small_model: bool,
) -> String {
    let base = if for_local_small_model {
        resolve_local_small_model_base_prompt(policy)
    } else {
        policy.base_prompt.clone()
    };
    let mut sections = vec![base];

    if policy.translate_to_english && !for_local_small_model {
        sections.push(
            "输出要求：请将最终整理后的内容准确翻译为自然、地道的英文输出，仅输出译文。".into(),
        );
    }

    // Collect merged glossary: prioritize live screen hotwords first, then top DB hotwords
    let mut terms: Vec<String> = Vec::new();
    let mut alias_hints: Vec<String> = Vec::new();
    if let Some(sv) = screen_vocab {
        for term in &sv.all_terms {
            if !terms.contains(term) {
                terms.push(term.clone());
            }
        }
    }
    if let Ok(hw) = db.list_hotwords(40) {
        for item in hw {
            let target = item.target.trim();
            if target.is_empty() {
                continue;
            }
            if !terms.contains(&target.to_string()) {
                terms.push(target.to_string());
            }
            if !for_local_small_model && !item.originals.is_empty() && alias_hints.len() < 16 {
                let good_aliases: Vec<&str> = item
                    .originals
                    .iter()
                    .map(|s| s.trim())
                    .filter(|s| s.chars().count() >= 2)
                    .take(2)
                    .collect();
                if !good_aliases.is_empty() {
                    alias_hints.push(format!("{}→{}", good_aliases.join("/"), target));
                }
            }
        }
    }

    let max_terms = if for_local_small_model { 14 } else { 36 };
    if !terms.is_empty() {
        sections.push(format!(
            "优先准确拼写以下专词（仅在原文提及时使用）：{}",
            terms
                .into_iter()
                .take(max_terms)
                .collect::<Vec<_>>()
                .join("、")
        ));
    }
    if !alias_hints.is_empty() {
        sections.push(format!("常见同音误识纠偏参考：{}", alias_hints.join("；")));
    }

    if include_learning && !for_local_small_model {
        if let Ok(pref_ctx) = build_prompt_preference_context(db, app_name) {
            if !pref_ctx.trim().is_empty() {
                sections.push(format!("用户个人偏好与历史纠错规则：\n{pref_ctx}"));
            }
        }
    }

    // Recent 2 utterances from the same app within 10 minutes for cross-sentence continuity
    if !for_local_small_model {
        if let Ok(recent) = db.list_recent_same_app_texts(app_name, 600, 2) {
            if !recent.is_empty() {
                let ctx_lines: Vec<String> = recent
                    .iter()
                    .map(|s| {
                        let safe = redact_sensitive_text(s);
                        let clipped: String = safe.chars().take(100).collect();
                        format!("- {clipped}")
                    })
                    .collect();
                sections.push(format!(
                    "近期同应用上文（仅用于保持人名/术语和语义连贯，严禁重复输出）：\n{}",
                    ctx_lines.join("\n")
                ));
            }
        }
    }

    if !for_local_small_model {
        sections.push(
            "要求：去除口癖与卡壳重复，修正同音误识和标点，必须完整保留原文全部句子不得截断或漏掉结尾，只输出最终正文。"
                .into(),
        );
    }
    sections.join("\n")
}

#[derive(Clone)]
struct CachedGlossaryRules {
    db_id: usize,
    vocab_version: u64,
    app_scope: String,
    replacements: Vec<(String, String, bool)>,
    omit_trailing_period: bool,
}

fn load_or_build_glossary_rules(db: &Database, app_name: &str) -> CachedGlossaryRules {
    use std::sync::{Mutex, OnceLock};

    static CACHE: OnceLock<Mutex<Vec<CachedGlossaryRules>>> = OnceLock::new();
    let db_id = db.cache_identity();
    let version = db.vocab_version();
    let app_scope = app_scope_key(app_name);
    let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));

    if let Ok(guard) = cache.lock() {
        if let Some(hit) = guard
            .iter()
            .find(|c| c.db_id == db_id && c.vocab_version == version && c.app_scope == app_scope)
        {
            return hit.clone();
        }
    }

    let app_lower = app_name.trim().to_ascii_lowercase();
    let mut replacements: Vec<(String, String, bool)> = Vec::new();

    // 1. Hotwords alias replacement (longest alias first to avoid partial shadowing)
    if let Ok(hotwords) = db.list_hotwords(250) {
        let mut pairs: Vec<(String, String, bool)> = Vec::new();
        for hw in hotwords {
            if hw.status != "active" || hw.target.trim().is_empty() {
                continue;
            }
            let target = hw.target.trim();
            for orig in hw.originals {
                let o = orig.trim();
                if o.is_empty() || o.eq_ignore_ascii_case(target) {
                    continue;
                }
                if o.is_ascii() && o.len() < 3 && !hw.force_replace {
                    continue;
                }
                pairs.push((o.to_string(), target.to_string(), o.is_ascii()));
            }
        }
        pairs.sort_by_key(|a| std::cmp::Reverse(a.0.len()));
        replacements.extend(pairs);
    }

    // 2. Migrated vocabulary_corrections (global or matching app_name)
    if let Ok(corrs) = db.list_vocabulary_corrections(120) {
        for c in corrs {
            let orig = c.original_text.trim();
            let right = c.corrected_text.trim();
            if orig.is_empty() || right.is_empty() || orig.eq_ignore_ascii_case(right) {
                continue;
            }
            if orig.is_ascii() && orig.len() < 3 {
                continue;
            }
            let app_ok = c.is_global
                || (!app_lower.is_empty()
                    && c.target_apps
                        .iter()
                        .any(|a| a.to_ascii_lowercase().contains(&app_lower)));
            if !app_ok {
                continue;
            }
            replacements.push((orig.to_string(), right.to_string(), orig.is_ascii()));
        }
    }

    // 2b. High-confidence learned word corrections (positive_count >= 2)
    for scope in [app_scope.as_str(), "global"] {
        if let Ok(rules) = db.list_learning_rules(Some(scope)) {
            for r in rules {
                if r.category != "correction" || r.positive_count < 2 || r.status != "active" {
                    continue;
                }
                let orig = r.wrong_form.trim();
                let right = r.right_form.trim();
                if orig.is_empty()
                    || right.is_empty()
                    || orig.eq_ignore_ascii_case(right)
                    || (orig.is_ascii() && orig.len() < 3)
                {
                    continue;
                }
                replacements.push((orig.to_string(), right.to_string(), orig.is_ascii()));
            }
        }
    }

    let omit_trailing_period = votype_core::learning::should_omit_trailing_period(db, app_name);
    let built = CachedGlossaryRules {
        db_id,
        vocab_version: version,
        app_scope,
        replacements,
        omit_trailing_period,
    };
    if let Ok(mut guard) = cache.lock() {
        // Evict stale versions for this DB and cap per-app cache size cleanly.
        guard.retain(|c| !(c.db_id == db_id && c.vocab_version != version));
        if guard.len() >= 24 {
            guard.remove(0);
        }
        guard.push(built.clone());
    }
    built
}

/// Applies deterministic user hotword aliases (`originals -> target`) and migrated
/// `vocabulary_corrections` safely (strict word boundaries for ASCII tokens) and
/// collapses stray duplicate Chinese punctuation (`。。` -> `。`).
/// Backed by an O(1) versioned in-memory rule cache invalidated on any vocab/learning write.
pub fn apply_deterministic_glossary(db: &Database, app_name: &str, input: &str) -> String {
    let mut text = input.trim().to_string();
    if text.is_empty() {
        return text;
    }

    let cached = load_or_build_glossary_rules(db, app_name);
    for (orig, target, is_ascii) in &cached.replacements {
        text = replace_term_safely(&text, orig, target, *is_ascii);
    }

    // 3. Collapse accidental repeated Chinese punctuation
    for (dup, single) in [
        ("。。", "。"),
        (",,", ","),
        ("，，", "，"),
        ("？？", "？"),
        ("！！", "！"),
    ] {
        while text.contains(dup) {
            text = text.replace(dup, single);
        }
    }

    // 4. Apply cached per-app punctuation preferences (e.g. omitting trailing `。` in chat apps)
    if cached.omit_trailing_period && text.ends_with('。') && !text.ends_with("。。") {
        let trimmed = text.trim_end_matches('。').trim_end();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    text
}

/// Extracts fresh domain/technical terms from the most recent 2 utterances in the same app
/// (within 10 minutes) so local small models keep cross-sentence terminology consistent.
pub fn collect_recent_same_app_hotwords(db: &Database, app_name: &str) -> Vec<String> {
    let Ok(recent) = db.list_recent_same_app_texts(app_name, 600, 2) else {
        return Vec::new();
    };
    if recent.is_empty() {
        return Vec::new();
    }
    let joined = recent.join("\n");
    extract_screen_hotwords(&ScreenVocabInput {
        app_name: Some(app_name.to_string()),
        window_title: None,
        selection_text: None,
        screen_body_text: joined,
    })
    .all_terms
}

fn replace_term_safely(
    haystack: &str,
    needle: &str,
    replacement: &str,
    ascii_word: bool,
) -> String {
    if !ascii_word {
        return haystack.replace(needle, replacement);
    }
    let hay_lower = haystack.to_ascii_lowercase();
    let needle_lower = needle.to_ascii_lowercase();
    if !hay_lower.contains(&needle_lower) {
        return haystack.to_string();
    }

    let bytes = haystack.as_bytes();
    let mut out = String::with_capacity(haystack.len());
    let mut cursor = 0usize;
    while let Some(rel) = hay_lower[cursor..].find(&needle_lower) {
        let start = cursor + rel;
        let end = start + needle_lower.len();
        let left_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
        let right_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        out.push_str(&haystack[cursor..start]);
        if left_ok && right_ok {
            out.push_str(replacement);
        } else {
            out.push_str(&haystack[start..end]);
        }
        cursor = end;
    }
    out.push_str(&haystack[cursor..]);
    out
}

/// Probes foreground app window title, selected text, and bounded AX body text
/// without ever blocking the main UI thread or crashing on unsupported apps.
pub fn probe_screen_context(
    pid: i32,
    app_name: &str,
    extract_vocab: bool,
) -> ScreenContextSnapshot {
    #[cfg(target_os = "macos")]
    let (window_title, selected_text, focused_body) = macos_ax::read_ax_context(pid);

    #[cfg(not(target_os = "macos"))]
    let (window_title, selected_text, focused_body) = {
        let _ = pid;
        (None::<String>, None::<String>, String::new())
    };

    let selected_text = selected_text.filter(|s| !s.trim().is_empty());

    let hotwords = if extract_vocab {
        extract_screen_hotwords(&ScreenVocabInput {
            app_name: (!app_name.is_empty()).then(|| app_name.to_string()),
            window_title: window_title.clone(),
            selection_text: selected_text.clone(),
            screen_body_text: focused_body.clone(),
        })
    } else {
        ScreenVocabResult::default()
    };

    ScreenContextSnapshot {
        app_name: app_name.to_string(),
        window_title,
        selected_text,
        focused_body,
        hotwords,
    }
}

/// Captures currently selected text for global selection voice rewrite:
/// tries native AX `AXSelectedText` first, then falls back to clipboard-preserving `Cmd+C`
/// unless disabled by the matched per-app rule.
pub fn capture_selection_for_rewrite(pid: i32, disable_clipboard_fallback: bool) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let (_, ax_sel, _) = macos_ax::read_ax_context(pid);
        if let Some(s) = ax_sel.filter(|t| !t.trim().is_empty()) {
            return Some(s);
        }
        if disable_clipboard_fallback || !MacOsPasteBackend::is_accessibility_trusted() {
            return None;
        }
        macos_ax::capture_selection_via_safe_copy()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (pid, disable_clipboard_fallback);
        None
    }
}

/// Records an immediate edit correction (e.g. from the Edit Popup or post-insert AX watch),
/// synthesizes a draft PreferenceProfile once ready, and returns a concise human-readable
/// feedback notice (e.g. `"已学会词条：Gateway"` or `"已记住习惯：此应用省略句尾句号"`) when learned.
pub fn learn_from_user_edit(
    db: &Database,
    history_id: Option<i64>,
    app_name: &str,
    inserted_text: &str,
    edited_text: &str,
    kind: &str,
) -> Option<String> {
    if inserted_text.trim() == edited_text.trim() {
        return None;
    }
    let outcome = record_correction_sample_detailed(
        db,
        history_id,
        app_name,
        inserted_text,
        edited_text,
        kind,
    )
    .ok()??;
    let _ = synthesize_preference_profile_if_ready(db, app_name);

    if let Some(first_word) = outcome.learned_words.first() {
        let right: String = first_word.right.chars().take(18).collect();
        return Some(format!("已学会词条：{right}"));
    }
    if outcome.learned_omit_trailing_period {
        return Some("已记住标点习惯：省略句尾句号".into());
    }
    None
}

/// Spawns a non-intrusive delayed AX read after external paste to learn manual user fixes
/// and invokes `on_learned` with a short toast notice when a new word or punctuation habit is learned.
pub fn spawn_post_insert_ax_watch(
    db_path: std::path::PathBuf,
    origin_pid: i32,
    origin_app: String,
    history_id: Option<i64>,
    inserted_text: String,
    on_learned: Option<Arc<dyn Fn(String) + Send + Sync>>,
) {
    if origin_pid <= 0 || inserted_text.trim().is_empty() {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(4));
        #[cfg(target_os = "macos")]
        {
            if !MacOsPasteBackend::is_accessibility_trusted() {
                return;
            }
            if let Ok(focus) = MacOsPasteBackend.probe_focus() {
                if focus.pid != origin_pid || focus.is_secure_field {
                    return;
                }
            }
            let (_, _, body) = macos_ax::read_ax_context(origin_pid);
            let trimmed_body = body.trim();
            if trimmed_body.is_empty() || trimmed_body == inserted_text.trim() {
                return;
            }
            // Only compare when the focused field holds a comparable short span around the pasted text
            if trimmed_body.chars().count() <= inserted_text.chars().count() + 80 {
                if let Ok(db) = Database::open(&db_path) {
                    if let Some(notice) = learn_from_user_edit(
                        &db,
                        history_id,
                        &origin_app,
                        &inserted_text,
                        trimmed_body,
                        "post_insert",
                    ) {
                        if let Some(cb) = on_learned {
                            cb(notice);
                        }
                    }
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (db_path, origin_app, history_id, on_learned);
    });
}

#[cfg(target_os = "macos")]
mod macos_ax {
    use objc2_app_kit::NSPasteboard;
    use objc2_core_foundation::{CFString, CFType};
    use objc2_core_graphics::{
        CGEvent, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
    };
    use objc2_foundation::NSString;
    use std::ffi::c_void;
    use std::ptr::null_mut;
    use std::time::Duration;
    use votype_core::paste::macos::MacOsPasteBackend;
    use votype_core::paste::PasteBackend;

    const KEYCODE_C: u16 = 8;
    const K_AX_VALUE_CF_RANGE_TYPE: u32 = 4;
    const SELECTED_TEXT_MAX_CHARS: usize = 12_000;

    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    struct AxCFRange {
        location: i64,
        length: i64,
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXUIElementCreateSystemWide() -> *const c_void;
        fn AXUIElementCreateApplication(pid: i32) -> *const c_void;
        fn AXUIElementSetMessagingTimeout(element: *const c_void, timeout_in_seconds: f32) -> i32;
        fn AXUIElementCopyAttributeValue(
            element: *const c_void,
            attribute: *const c_void,
            value: *mut *const c_void,
        ) -> i32;
        fn AXUIElementCopyParameterizedAttributeValue(
            element: *const c_void,
            parameterized_attribute: *const c_void,
            parameter: *const c_void,
            result: *mut *const c_void,
        ) -> i32;
        fn AXValueGetValue(value: *const c_void, value_type: u32, value_ptr: *mut c_void) -> bool;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(cf: *const c_void);
    }

    fn ax_copy_attr(elem: *const c_void, attr_name: &str) -> Option<*const c_void> {
        if elem.is_null() {
            return None;
        }
        let attr = CFString::from_str(attr_name);
        let mut out: *const c_void = null_mut();
        let err = unsafe {
            AXUIElementCopyAttributeValue(
                elem,
                (&*attr as *const CFString).cast::<c_void>(),
                &mut out,
            )
        };
        if err == 0 && !out.is_null() {
            Some(out)
        } else {
            None
        }
    }

    fn ax_copy_param_attr(
        elem: *const c_void,
        attr_name: &str,
        param: *const c_void,
    ) -> Option<*const c_void> {
        if elem.is_null() || param.is_null() {
            return None;
        }
        let attr = CFString::from_str(attr_name);
        let mut out: *const c_void = null_mut();
        let err = unsafe {
            AXUIElementCopyParameterizedAttributeValue(
                elem,
                (&*attr as *const CFString).cast::<c_void>(),
                param,
                &mut out,
            )
        };
        if err == 0 && !out.is_null() {
            Some(out)
        } else {
            None
        }
    }

    fn cf_ptr_to_string(ptr: *const c_void) -> Option<String> {
        if ptr.is_null() {
            return None;
        }
        unsafe {
            let cf_type = &*(ptr as *const CFType);
            let res = cf_type.downcast_ref::<CFString>().map(|s| s.to_string());
            CFRelease(ptr);
            res
        }
    }

    fn truncate_chars(text: &str, max_chars: usize) -> String {
        match text.char_indices().nth(max_chars) {
            Some((idx, _)) => text[..idx].to_string(),
            None => text.to_string(),
        }
    }

    fn utf16_slice(text: &str, location: i64, length: i64) -> Option<String> {
        if location < 0 || length <= 0 {
            return None;
        }
        let start_u16 = location as usize;
        let end_u16 = start_u16.saturating_add(length as usize);
        let mut u16_pos = 0usize;
        let mut start_byte: Option<usize> = None;
        let mut end_byte: Option<usize> = None;
        for (byte_idx, ch) in text.char_indices() {
            if start_byte.is_none() && u16_pos >= start_u16 {
                start_byte = Some(byte_idx);
            }
            if u16_pos >= end_u16 {
                end_byte = Some(byte_idx);
                break;
            }
            u16_pos += ch.len_utf16();
        }
        let sb = start_byte?;
        let eb = end_byte.unwrap_or(text.len());
        if eb <= sb {
            return None;
        }
        let slice = &text[sb..eb];
        (!slice.trim().is_empty()).then(|| truncate_chars(slice, SELECTED_TEXT_MAX_CHARS))
    }

    /// Reads selected text from a focused AX element across native Cocoa, Carbon/Range,
    /// and WebKit/Blink (`AXSelectedTextMarkerRange`, used by Electron/Chrome/Safari/Antigravity).
    fn read_selected_text_from_focused(focused: *const c_void, full_value: &str) -> Option<String> {
        if focused.is_null() {
            return None;
        }
        if let Some(role) = ax_copy_attr(focused, "AXRole").and_then(cf_ptr_to_string) {
            if role.eq_ignore_ascii_case("AXSecureTextField") {
                return None;
            }
        }

        // 1. Direct AXSelectedText
        if let Some(sel) = ax_copy_attr(focused, "AXSelectedText")
            .and_then(cf_ptr_to_string)
            .filter(|s| !s.trim().is_empty())
        {
            return Some(truncate_chars(&sel, SELECTED_TEXT_MAX_CHARS));
        }

        // 2. Standard AXSelectedTextRange -> AXStringForRange or UTF-16 slice of AXValue
        if let Some(range_ptr) = ax_copy_attr(focused, "AXSelectedTextRange") {
            let mut cf_range = AxCFRange {
                location: 0,
                length: 0,
            };
            let ok = unsafe {
                AXValueGetValue(
                    range_ptr,
                    K_AX_VALUE_CF_RANGE_TYPE,
                    (&mut cf_range as *mut AxCFRange).cast::<c_void>(),
                )
            };
            let from_range = if ok && cf_range.location >= 0 && cf_range.length > 0 {
                ax_copy_param_attr(focused, "AXStringForRange", range_ptr)
                    .and_then(cf_ptr_to_string)
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| truncate_chars(&s, SELECTED_TEXT_MAX_CHARS))
                    .or_else(|| utf16_slice(full_value, cf_range.location, cf_range.length))
            } else {
                None
            };
            unsafe { CFRelease(range_ptr) };
            if from_range.is_some() {
                return from_range;
            }
        }

        // 3. WebKit/Blink fallback (Electron / Antigravity / Cursor / Chrome / Safari):
        //    AXSelectedTextMarkerRange -> AXStringForTextMarkerRange
        if let Some(marker_range) = ax_copy_attr(focused, "AXSelectedTextMarkerRange") {
            let from_marker =
                ax_copy_param_attr(focused, "AXStringForTextMarkerRange", marker_range)
                    .and_then(cf_ptr_to_string)
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| truncate_chars(&s, SELECTED_TEXT_MAX_CHARS));
            unsafe { CFRelease(marker_range) };
            if from_marker.is_some() {
                return from_marker;
            }
        }

        None
    }

    /// Reads `(window_title, selected_text, focused_value_snippet)` for `pid` via macOS AX.
    pub fn read_ax_context(pid: i32) -> (Option<String>, Option<String>, String) {
        if pid <= 0 || !MacOsPasteBackend::is_accessibility_trusted() {
            return (None, None, String::new());
        }
        let app_el = unsafe { AXUIElementCreateApplication(pid) };
        if app_el.is_null() {
            return (None, None, String::new());
        }
        unsafe {
            let _ = AXUIElementSetMessagingTimeout(app_el, 0.15);
        }

        let window_title = ax_copy_attr(app_el, "AXFocusedWindow").and_then(|win| {
            let title = ax_copy_attr(win, "AXTitle").and_then(cf_ptr_to_string);
            unsafe { CFRelease(win) };
            title
        });

        // Prefer SystemWide AXFocusedUIElement first (resolves inner Electron/WebKit editors more reliably),
        // then fall back to app-scoped AXFocusedUIElement.
        let sys_el = unsafe { AXUIElementCreateSystemWide() };
        let focused_ptr = if !sys_el.is_null() {
            unsafe {
                let _ = AXUIElementSetMessagingTimeout(sys_el, 0.15);
            }
            let f = ax_copy_attr(sys_el, "AXFocusedUIElement");
            unsafe { CFRelease(sys_el) };
            f.or_else(|| ax_copy_attr(app_el, "AXFocusedUIElement"))
        } else {
            ax_copy_attr(app_el, "AXFocusedUIElement")
        };

        let (selected_text, focused_body) = if let Some(focused) = focused_ptr {
            unsafe {
                let _ = AXUIElementSetMessagingTimeout(focused, 0.15);
            }
            let is_secure = ax_copy_attr(focused, "AXRole")
                .and_then(cf_ptr_to_string)
                .is_some_and(|r| r.eq_ignore_ascii_case("AXSecureTextField"));
            if is_secure {
                unsafe { CFRelease(focused) };
                (None, String::new())
            } else {
                let val = ax_copy_attr(focused, "AXValue")
                    .and_then(cf_ptr_to_string)
                    .unwrap_or_default();
                let sel = read_selected_text_from_focused(focused, &val);
                let desc = if val.is_empty() {
                    ax_copy_attr(focused, "AXTitle")
                        .and_then(cf_ptr_to_string)
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                unsafe { CFRelease(focused) };
                let body: String = if !val.is_empty() { val } else { desc }
                    .chars()
                    .take(1200)
                    .collect();
                (sel, body)
            }
        } else {
            (None, String::new())
        };

        unsafe { CFRelease(app_el) };
        (window_title, selected_text, focused_body)
    }

    /// Safely copies current selection via `Cmd+C`, reads plain text, and restores prior clipboard.
    /// Uses `CGEventSourceStateID::Private` so physically held hotkey modifiers (e.g. Option/Fn)
    /// never pollute the synthetic `Cmd+C` into `Cmd+Opt+C`.
    pub fn capture_selection_via_safe_copy() -> Option<String> {
        let backend = MacOsPasteBackend;
        let snapshot = backend.snapshot_clipboard().ok()?;
        let before_count = snapshot.change_count;

        let source = CGEventSource::new(CGEventSourceStateID::Private)
            .or_else(|| CGEventSource::new(CGEventSourceStateID::CombinedSessionState))?;
        let down = CGEvent::new_keyboard_event(Some(&source), KEYCODE_C, true)?;
        let up = CGEvent::new_keyboard_event(Some(&source), KEYCODE_C, false)?;
        CGEvent::set_flags(Some(&down), CGEventFlags::MaskCommand);
        CGEvent::set_flags(Some(&up), CGEventFlags::MaskCommand);
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&down));
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&up));

        let pb = NSPasteboard::generalPasteboard();
        let mut captured = None;
        for _ in 0..12 {
            std::thread::sleep(Duration::from_millis(15));
            let after_count = pb.changeCount() as i64;
            if after_count != before_count {
                let uti = NSString::from_str("public.utf8-plain-text");
                captured = pb.stringForType(&uti).map(|s| s.to_string());
                break;
            }
        }

        let _ = backend.restore_clipboard(&snapshot);
        captured.filter(|s| !s.trim().is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use votype_core::settings::TitleRule;

    #[test]
    fn resolves_per_app_rule_and_window_title_override() {
        let mut settings = AppSettings::default();
        settings.prompts.push(PromptSkill {
            id: "code_comment".into(),
            name: "代码注释".into(),
            description: String::new(),
            prompt: "整理为简洁英文技术注释".into(),
            output_mode: "polish".into(),
            enabled: true,
            model_id: None,
        });
        settings.per_app_rules.push(PerAppRule {
            id: "r1".into(),
            name: "编辑器规则".into(),
            apps: vec!["Cursor".into()],
            review_policy: "never".into(),
            prompt_id: Some("code_comment".into()),
            translate_to_english: true,
            disable_selection_clipboard_fallback: true,
            title_rules: vec![TitleRule {
                id: "t1".into(),
                pattern: "pr-review".into(),
                match_type: "text".into(),
                review_policy: "always".into(),
                prompt_id: None,
            }],
        });

        let normal = resolve_app_prompt_policy(&settings, "Cursor", Some("main.rs - Cursor"));
        assert_eq!(normal.prompt_id, "code_comment");
        assert!(normal.translate_to_english);
        assert_eq!(normal.review_policy, "never");

        let pr = resolve_app_prompt_policy(&settings, "Cursor", Some("PR-Review #12 - Cursor"));
        assert_eq!(pr.review_policy, "always");
    }

    #[test]
    fn deterministic_glossary_replaces_aliases_respecting_ascii_boundaries() {
        let db = Database::open_in_memory().unwrap();
        db.upsert_hotword(
            "Claude Code",
            &["Cloud code".into()],
            "tool",
            true,
            1_700_000_000,
        )
        .unwrap();
        db.upsert_hotword(
            "OpenAI",
            &["OpenII".into(), "open eye".into()],
            "brand",
            false,
            1_700_000_000,
        )
        .unwrap();

        let fixed =
            apply_deterministic_glossary(&db, "Cursor", "我在用 cloud code 调 OpenII 接口。。");
        assert_eq!(fixed, "我在用 Claude Code 调 OpenAI 接口。");
    }

    #[test]
    fn screen_context_selection_gate_requires_non_empty_selected_text() {
        let mut ctx = ScreenContextSnapshot {
            app_name: "Cursor".into(),
            window_title: Some("pipeline.rs - Cursor".into()),
            selected_text: None,
            focused_body: "fn main() { println!(\"hello\"); }".into(),
            hotwords: ScreenVocabResult::default(),
        };
        assert!(!ctx.has_selected_text());
        assert_eq!(ctx.non_empty_selected_text(), None);

        ctx.selected_text = Some("   \n\t  ".into());
        assert!(!ctx.has_selected_text());
        assert_eq!(ctx.non_empty_selected_text(), None);

        ctx.selected_text = Some("  重构这个函数  ".into());
        assert!(ctx.has_selected_text());
        assert_eq!(ctx.non_empty_selected_text(), Some("重构这个函数"));
    }
}
