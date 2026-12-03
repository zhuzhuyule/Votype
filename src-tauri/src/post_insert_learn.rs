//! Post-insert silent differential correction learning & undoable hotword loop.
//!
//! After Votype pastes dictated text into an external editable field, this module
//! spawns a non-blocking background watcher (using `tauri::async_runtime::spawn`,
//! never `tokio::spawn`) that:
//! 1. Waits briefly for the target app to absorb the paste and captures a baseline
//!    `EditableSnapshot` containing the inserted fragment.
//! 2. Polls within a bounded watch window (up to 8s), guarding against:
//!    - Focus / element changes (`element_id` & `role` must match baseline),
//!    - Active IME pre-edit composition (`is_composing == true` is deferred),
//!    - Implausible edits (clearing, large rewrites, big pastes, pure punctuation/whitespace,
//!      or edits outside the inserted fragment window).
//! 3. Once the edit settles for ~1.2s, extracts 1~2 plausible word-level corrections via
//!    `VocabularyManager::analyze_edit_diff`, writes them via `HotwordManager`, stores a
//!    bounded TTL undo spec in memory, and displays a lightweight undoable overlay toast.

use crate::ax_snapshot::{self, EditableSnapshot, SnapshotStatus};
use crate::managers::history::HistoryManager;
use crate::managers::hotword::HotwordManager;
use crate::managers::vocabulary::{VocabularyManager, WordDiff};
use crate::notices::{self, NoticeAction, OverlayNotice};
use crate::settings::HotwordScenario;
use anyhow::Result;
use log::{debug, info, warn};
use once_cell::sync::Lazy;
use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

/// Initial delay after paste before grabbing the post-insert baseline snapshot.
pub(crate) const BASELINE_DELAY_MS: u64 = 350;
/// Secondary retry delay if the target app hasn't reflected the pasted text yet.
const BASELINE_RETRY_DELAY_MS: u64 = 250;
/// Polling cadence while watching for user corrections.
const POLL_INTERVAL_MS: u64 = 250;
/// Quiet period after the last observed change before running diff analysis.
pub(crate) const STABILITY_QUIET_DURATION: Duration = Duration::from_millis(1200);
/// Hard cap on the watch window after baseline capture.
pub(crate) const WATCH_MAX_DURATION: Duration = Duration::from_secs(8);

/// Maximum inserted text length eligible for post-insert diff watching.
const MAX_WATCHED_INSERT_CHARS: usize = 2000;
/// Maximum number of word-level corrections learned from a single edit.
const MAX_CORRECTIONS_PER_EDIT: usize = 2;
/// Minimum meaningful character length for a learned hotword original/target.
const MIN_TERM_CHARS: usize = 2;
/// Maximum character length for a single replacement term.
const MAX_TERM_CHARS: usize = 24;
/// Maximum net length expansion allowed before treating an edit as a large paste.
const MAX_EDIT_GROWTH_CHARS: usize = 24;
/// Boundary slack (in chars) around the inserted span for fragment anchoring.
const SPAN_BOUNDARY_TOLERANCE: usize = 2;

/// In-memory undo token retention limits.
const UNDO_TOKEN_TTL: Duration = Duration::from_secs(120);
const UNDO_TOKEN_CAPACITY: usize = 32;

/// Monotonic generation counter; every new paste invalidates any previous watch task.
static WATCH_GENERATION: AtomicU64 = AtomicU64::new(0);
/// Monotonic counter for unique undo tokens.
static UNDO_TOKEN_SEQ: AtomicU64 = AtomicU64::new(0);

static UNDO_STORE: Lazy<Mutex<UndoTokenStore>> =
    Lazy::new(|| Mutex::new(UndoTokenStore::default()));

/// Character span `[start_char, end_char)` inside a baseline snapshot's `full_text`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextSpan {
    pub start_char: usize,
    pub end_char: usize,
}

/// Decision produced by one polling step of [`WatchSession`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PollDecision {
    Continue,
    Abort(&'static str),
    Evaluate {
        original_fragment: String,
        edited_fragment: String,
    },
}

/// Pure state machine driving the post-insert watch window.
#[derive(Debug, Clone)]
pub struct WatchSession {
    baseline: EditableSnapshot,
    span: TextSpan,
    started_at: Instant,
    last_observed_text: String,
    last_change_at: Option<Instant>,
    saw_edit: bool,
}

impl WatchSession {
    /// Create a watch session from a post-insert baseline snapshot.
    /// Returns `None` if focus identity is missing, IME is actively composing,
    /// or the inserted text cannot be located in `baseline.full_text`.
    pub fn new(baseline: EditableSnapshot, inserted_text: &str, now: Instant) -> Option<Self> {
        if baseline.element_id.is_empty() || baseline.role.is_empty() {
            return None;
        }
        if baseline.is_composing {
            return None;
        }
        let span = locate_inserted_span(&baseline, inserted_text)?;
        let last_observed_text = baseline.full_text.clone();
        Some(Self {
            baseline,
            span,
            started_at: now,
            last_observed_text,
            last_change_at: None,
            saw_edit: false,
        })
    }

    /// Advance the watch session with a freshly sampled snapshot (or error).
    pub fn step(
        &mut self,
        sample: std::result::Result<EditableSnapshot, SnapshotStatus>,
        now: Instant,
    ) -> PollDecision {
        if now.saturating_duration_since(self.started_at) >= WATCH_MAX_DURATION {
            return PollDecision::Abort("watch_timeout");
        }

        let current = match sample {
            Ok(snap) => snap,
            Err(_) => return PollDecision::Abort("snapshot_unavailable"),
        };

        // Guard 1: same-origin focus check (element_id & role must match exactly).
        if !is_same_focus_origin(&self.baseline, &current) {
            return PollDecision::Abort("focus_changed");
        }

        // Guard 2: IME pre-edit exclusion. Never evaluate raw Pinyin/Kana composition;
        // keep deferring and refresh `last_change_at` so quiet period only starts
        // after composition actually commits.
        if should_defer_for_ime(&current) {
            self.last_change_at = Some(now);
            return PollDecision::Continue;
        }

        if current.full_text != self.last_observed_text {
            self.last_observed_text = current.full_text;
            self.saw_edit = self.last_observed_text != self.baseline.full_text;
            self.last_change_at = if self.saw_edit { Some(now) } else { None };
            return PollDecision::Continue;
        }

        if !self.saw_edit {
            return PollDecision::Continue;
        }

        if let Some(changed_at) = self.last_change_at {
            if now.saturating_duration_since(changed_at) >= STABILITY_QUIET_DURATION {
                return match extract_edited_fragment(
                    &self.baseline.full_text,
                    self.span,
                    &self.last_observed_text,
                ) {
                    Some((original_fragment, edited_fragment)) => PollDecision::Evaluate {
                        original_fragment,
                        edited_fragment,
                    },
                    None => PollDecision::Abort("edit_outside_inserted_span"),
                };
            }
        }

        PollDecision::Continue
    }
}

/// Guard 1: Verify that `current` still refers to the exact same focused UI element
/// as `baseline` (both `element_id` and `role` must be non-empty and identical).
pub fn is_same_focus_origin(baseline: &EditableSnapshot, current: &EditableSnapshot) -> bool {
    !baseline.element_id.is_empty()
        && !current.element_id.is_empty()
        && baseline.element_id == current.element_id
        && !baseline.role.is_empty()
        && baseline.role == current.role
}

/// Guard 2: Returns `true` when the focused editor currently has active IME
/// pre-edit (marked) text, meaning sampling must be deferred.
pub fn should_defer_for_ime(current: &EditableSnapshot) -> bool {
    current.is_composing
}

/// Locate the char span `[start_char, end_char)` of `inserted_text` inside `baseline.full_text`.
/// When multiple occurrences exist, picks the one whose end is closest to `baseline.cursor_char`.
pub fn locate_inserted_span(baseline: &EditableSnapshot, inserted_text: &str) -> Option<TextSpan> {
    let candidates = [
        inserted_text,
        inserted_text.trim_end(),
        inserted_text.trim(),
    ];

    for needle in candidates {
        if needle.is_empty() {
            continue;
        }
        let needle_chars = needle.chars().count();
        let mut best: Option<(usize, TextSpan)> = None;

        for (byte_idx, _) in baseline.full_text.match_indices(needle) {
            let start_char = baseline.full_text[..byte_idx].chars().count();
            let end_char = start_char + needle_chars;
            let dist = end_char.abs_diff(baseline.cursor_char);
            match best {
                None => {
                    best = Some((
                        dist,
                        TextSpan {
                            start_char,
                            end_char,
                        },
                    ))
                }
                Some((best_dist, best_span)) => {
                    if dist < best_dist
                        || (dist == best_dist
                            && end_char <= baseline.cursor_char
                            && best_span.end_char > baseline.cursor_char)
                    {
                        best = Some((
                            dist,
                            TextSpan {
                                start_char,
                                end_char,
                            },
                        ));
                    }
                }
            }
        }

        if let Some((_, span)) = best {
            return Some(span);
        }
    }

    None
}

/// Isolate the original and edited slices corresponding to the pasted `span`.
/// Returns `None` if the text did not change or if edits occurred outside the
/// inserted span (beyond a tiny boundary tolerance).
pub fn extract_edited_fragment(
    baseline_text: &str,
    span: TextSpan,
    current_text: &str,
) -> Option<(String, String)> {
    let base_chars: Vec<char> = baseline_text.chars().collect();
    let cur_chars: Vec<char> = current_text.chars().collect();

    if span.start_char >= span.end_char || span.end_char > base_chars.len() {
        return None;
    }
    if base_chars == cur_chars {
        return None;
    }

    let lcp = base_chars
        .iter()
        .zip(cur_chars.iter())
        .take_while(|(a, b)| a == b)
        .count();

    let max_suffix = (base_chars.len() - lcp).min(cur_chars.len() - lcp);
    let lcs = base_chars
        .iter()
        .rev()
        .zip(cur_chars.iter().rev())
        .take(max_suffix)
        .take_while(|(a, b)| a == b)
        .count();

    let base_change_end = base_chars.len() - lcs;

    // Require the edit to stay anchored to the pasted span.
    if lcp + SPAN_BOUNDARY_TOLERANCE < span.start_char
        || base_change_end > span.end_char + SPAN_BOUNDARY_TOLERANCE
    {
        return None;
    }

    let orig_start = span.start_char.min(lcp);
    let orig_end = span.end_char.max(base_change_end).min(base_chars.len());
    let tail_after_orig = base_chars.len() - orig_end;
    if orig_start + tail_after_orig > cur_chars.len() {
        return None;
    }
    let edit_end = cur_chars.len() - tail_after_orig;

    let original_fragment: String = base_chars[orig_start..orig_end].iter().collect();
    let edited_fragment: String = cur_chars[orig_start..edit_end].iter().collect();
    if original_fragment == edited_fragment {
        return None;
    }

    Some((original_fragment, edited_fragment))
}

/// Guard 3: Determine whether changing `original_fragment` into `edited_fragment`
/// looks like a plausible localized correction rather than clearing, a massive
/// rewrite, or pasting a large block of new text.
pub fn is_plausible_correction(original_fragment: &str, edited_fragment: &str) -> bool {
    let orig = original_fragment.trim();
    let edit = edited_fragment.trim();

    if orig.is_empty() || edit.is_empty() || orig == edit {
        return false;
    }

    let orig_chars: Vec<char> = orig.chars().collect();
    let edit_chars: Vec<char> = edit.chars().collect();
    let orig_len = orig_chars.len();
    let edit_len = edit_chars.len();

    // Reject large pastes / massive insertions.
    if edit_len > orig_len.saturating_add(MAX_EDIT_GROWTH_CHARS) {
        return false;
    }

    // Reject drastic shrinkage or expansion on non-trivial fragments.
    if orig_len >= 8 && orig_len.min(edit_len) * 2 < orig_len.max(edit_len) {
        return false;
    }

    // For very short single-term fragments, reject turning a short word into a full sentence.
    if orig_len < 8 && edit_len > orig_len * 3 + 6 {
        return false;
    }

    let lcp = orig_chars
        .iter()
        .zip(edit_chars.iter())
        .take_while(|(a, b)| a == b)
        .count();
    let max_suffix = (orig_len - lcp).min(edit_len - lcp);
    let lcs = orig_chars
        .iter()
        .rev()
        .zip(edit_chars.iter().rev())
        .take(max_suffix)
        .take_while(|(a, b)| a == b)
        .count();

    let unchanged = lcp + lcs;
    let changed_orig = orig_len.saturating_sub(unchanged);

    // Reject pure append/delete with zero replacement in the original text.
    if changed_orig == 0 {
        return false;
    }

    // For longer utterances (>16 chars), reject wholesale rewrites (>60% changed or no anchor).
    if orig_len > 16 && (unchanged < 2 || changed_orig * 10 > orig_len * 6) {
        return false;
    }

    true
}

fn is_meaningful_term(term: &str) -> bool {
    let trimmed = term.trim();
    if trimmed.is_empty() {
        return false;
    }
    let char_count = trimmed.chars().count();
    if char_count < MIN_TERM_CHARS || char_count > MAX_TERM_CHARS {
        return false;
    }
    // Must contain at least one letter/digit/ideograph (rejects pure punctuation/whitespace/symbols).
    trimmed.chars().any(|c| c.is_alphanumeric())
}

fn is_pure_numeric_like(term: &str) -> bool {
    let trimmed = term.trim();
    !trimmed.is_empty()
        && trimmed
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | ':' | '-' | '/' | '%' | ' '))
}

/// Validate a single word-level diff candidate before persisting it to the hotword library.
pub fn is_valid_correction_pair(diff: &WordDiff) -> bool {
    let orig = diff.original.trim();
    let corr = diff.corrected.trim();
    if orig.is_empty() || corr.is_empty() || orig == corr {
        return false;
    }
    if !is_meaningful_term(orig) || !is_meaningful_term(corr) {
        return false;
    }
    // Reject pure numeric edits (e.g. "2025" -> "2026").
    if is_pure_numeric_like(orig) && is_pure_numeric_like(corr) {
        return false;
    }
    true
}

/// Extract 1~2 plausible word-level corrections from a localized edit window,
/// reusing `VocabularyManager::analyze_edit_diff` and filtering out noise.
pub fn extract_plausible_corrections(
    original_fragment: &str,
    edited_fragment: &str,
) -> Vec<WordDiff> {
    if !is_plausible_correction(original_fragment, edited_fragment) {
        return Vec::new();
    }

    let raw_diffs = VocabularyManager::analyze_edit_diff(original_fragment, edited_fragment);
    if raw_diffs.is_empty() || raw_diffs.len() > MAX_CORRECTIONS_PER_EDIT {
        return Vec::new();
    }

    let mut seen = HashSet::new();
    let mut accepted = Vec::new();

    for diff in raw_diffs {
        if !is_valid_correction_pair(&diff) {
            continue;
        }
        let cleaned = WordDiff {
            original: diff.original.trim().to_string(),
            corrected: diff.corrected.trim().to_string(),
        };
        let key = (
            cleaned.original.to_lowercase(),
            cleaned.corrected.to_lowercase(),
        );
        if seen.insert(key) {
            accepted.push(cleaned);
        }
    }

    if accepted.len() > MAX_CORRECTIONS_PER_EDIT {
        return Vec::new();
    }

    accepted
}

/// Precise rollback record for one hotword mutation performed by post-insert auto-learning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UndoEntry {
    /// A brand-new hotword row was inserted; undo deletes it.
    Created {
        id: i64,
        target: String,
        original: String,
    },
    /// A new misrecognized form was appended to an existing hotword (and use_count incremented).
    AppendedOriginal {
        id: i64,
        target: String,
        added_original: String,
        previous_originals: Vec<String>,
        previous_force_replace_originals: Vec<String>,
        previous_category: String,
        previous_scenarios: Vec<HotwordScenario>,
        previous_user_override: bool,
        previous_last_used_at: Option<i64>,
    },
    /// Both target and original already existed; only use_count and last_used_at changed.
    IncrementedCount {
        id: i64,
        target: String,
        original: String,
        previous_last_used_at: Option<i64>,
    },
}

#[derive(Debug, Clone)]
pub struct UndoSpec {
    pub db_path: PathBuf,
    pub entries: Vec<UndoEntry>,
    pub created_at: Instant,
}

impl UndoSpec {
    pub fn learned_targets(&self) -> Vec<String> {
        let mut out = Vec::new();
        for entry in &self.entries {
            let target = match entry {
                UndoEntry::Created { target, .. }
                | UndoEntry::AppendedOriginal { target, .. }
                | UndoEntry::IncrementedCount { target, .. } => target,
            };
            if !out.iter().any(|t: &String| t.eq_ignore_ascii_case(target)) {
                out.push(target.clone());
            }
        }
        out
    }
}

#[derive(Default)]
struct UndoTokenStore {
    items: HashMap<String, UndoSpec>,
}

impl UndoTokenStore {
    fn prune(&mut self, now: Instant) {
        self.items
            .retain(|_, spec| now.saturating_duration_since(spec.created_at) <= UNDO_TOKEN_TTL);
        while self.items.len() >= UNDO_TOKEN_CAPACITY {
            let oldest_key = self
                .items
                .iter()
                .min_by_key(|(_, spec)| spec.created_at)
                .map(|(k, _)| k.clone());
            match oldest_key {
                Some(k) => {
                    self.items.remove(&k);
                }
                None => break,
            }
        }
    }

    fn insert(&mut self, token: String, spec: UndoSpec, now: Instant) {
        self.prune(now);
        self.items.insert(token, spec);
    }

    fn take_valid(&mut self, token: &str, now: Instant) -> Option<UndoSpec> {
        self.prune(now);
        self.items.remove(token)
    }
}

/// Apply extracted corrections to the hotword database using `HotwordManager`
/// and return an [`UndoSpec`] that can precisely revert every mutation.
pub fn apply_corrections_to_db(db_path: &Path, diffs: &[WordDiff]) -> Result<Option<UndoSpec>> {
    if diffs.is_empty() {
        return Ok(None);
    }

    let manager = HotwordManager::new(db_path.to_path_buf());
    let mut entries = Vec::new();

    for diff in diffs {
        let existing_before = manager
            .get_all()?
            .into_iter()
            .find(|hw| hw.target.eq_ignore_ascii_case(&diff.corrected));

        manager.record_auto_learned(&diff.corrected, &diff.original)?;

        match existing_before {
            Some(prev) => {
                let already_had_original = prev
                    .originals
                    .iter()
                    .any(|o| o.eq_ignore_ascii_case(&diff.original));
                if already_had_original {
                    entries.push(UndoEntry::IncrementedCount {
                        id: prev.id,
                        target: prev.target,
                        original: diff.original.clone(),
                        previous_last_used_at: prev.last_used_at,
                    });
                } else {
                    entries.push(UndoEntry::AppendedOriginal {
                        id: prev.id,
                        target: prev.target,
                        added_original: diff.original.clone(),
                        previous_originals: prev.originals,
                        previous_force_replace_originals: prev.force_replace_originals,
                        previous_category: prev.category,
                        previous_scenarios: prev.scenarios,
                        previous_user_override: prev.user_override,
                        previous_last_used_at: prev.last_used_at,
                    });
                }
            }
            None => {
                if let Some(created) = manager
                    .get_all()?
                    .into_iter()
                    .find(|hw| hw.target.eq_ignore_ascii_case(&diff.corrected))
                {
                    entries.push(UndoEntry::Created {
                        id: created.id,
                        target: created.target,
                        original: diff.original.clone(),
                    });
                }
            }
        }
    }

    if entries.is_empty() {
        return Ok(None);
    }

    Ok(Some(UndoSpec {
        db_path: db_path.to_path_buf(),
        entries,
        created_at: Instant::now(),
    }))
}

/// Precisely roll back all mutations captured in `spec`.
pub fn rollback_undo_spec(spec: &UndoSpec) -> Result<()> {
    let manager = HotwordManager::new(spec.db_path.clone());

    for entry in spec.entries.iter().rev() {
        match entry {
            UndoEntry::Created { id, target, .. } => {
                manager.delete(*id)?;
                info!(
                    "[PostInsertLearn] Undid newly learned hotword \"{}\" (id={})",
                    target, id
                );
            }
            UndoEntry::AppendedOriginal {
                id,
                target,
                added_original,
                previous_originals,
                previous_force_replace_originals,
                previous_category,
                previous_scenarios,
                previous_user_override,
                previous_last_used_at,
            } => {
                manager.update(
                    *id,
                    None,
                    previous_originals.clone(),
                    previous_force_replace_originals.clone(),
                    previous_category.clone(),
                    previous_scenarios.clone(),
                )?;
                let _ = manager.adjust_use_count(*id, -1)?;
                restore_hotword_metadata(
                    &spec.db_path,
                    *id,
                    Some(*previous_user_override),
                    *previous_last_used_at,
                )?;
                info!(
                    "[PostInsertLearn] Undid appended original \"{}\" from hotword \"{}\" (id={})",
                    added_original, target, id
                );
            }
            UndoEntry::IncrementedCount {
                id,
                target,
                previous_last_used_at,
                ..
            } => {
                let _ = manager.adjust_use_count(*id, -1)?;
                restore_hotword_metadata(&spec.db_path, *id, None, *previous_last_used_at)?;
                info!(
                    "[PostInsertLearn] Undid use_count increment for hotword \"{}\" (id={})",
                    target, id
                );
            }
        }
    }

    Ok(())
}

fn restore_hotword_metadata(
    db_path: &Path,
    id: i64,
    user_override: Option<bool>,
    last_used_at: Option<i64>,
) -> Result<()> {
    let conn = Connection::open(db_path)?;
    conn.busy_timeout(Duration::from_millis(5000))?;
    match user_override {
        Some(flag) => {
            conn.execute(
                "UPDATE hotwords SET user_override = ?1, last_used_at = ?2 WHERE id = ?3",
                params![flag, last_used_at, id],
            )?;
        }
        None => {
            conn.execute(
                "UPDATE hotwords SET last_used_at = ?1 WHERE id = ?2",
                params![last_used_at, id],
            )?;
        }
    }
    Ok(())
}

fn next_undo_token() -> String {
    let seq = UNDO_TOKEN_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    format!("pil-{}", seq)
}

fn register_undo_spec(spec: UndoSpec) -> String {
    let token = next_undo_token();
    let mut store = UNDO_STORE.lock().unwrap_or_else(PoisonError::into_inner);
    store.insert(token.clone(), spec, Instant::now());
    token
}

/// Undo a recently auto-learned post-insert hotword batch by token.
/// Returns `Ok(true)` if rolled back, `Ok(false)` if the token was unknown/expired/already undone.
pub fn undo_post_insert_hotword(token: &str) -> std::result::Result<bool, String> {
    let spec = {
        let mut store = UNDO_STORE.lock().unwrap_or_else(PoisonError::into_inner);
        store.take_valid(token, Instant::now())
    };

    let Some(spec) = spec else {
        debug!(
            "[PostInsertLearn] Undo token '{}' not found or expired",
            token
        );
        return Ok(false);
    };

    rollback_undo_spec(&spec).map_err(|e| format!("Failed to undo learned hotword: {}", e))?;
    Ok(true)
}

pub(crate) fn is_self_app_name(app_name: Option<&str>) -> bool {
    app_name
        .map(str::trim)
        .is_some_and(|name| name.eq_ignore_ascii_case("votype"))
}

/// Format the concise toast title shown when new hotword correction(s) are learned.
pub fn format_learned_notice_title(targets: &[String]) -> String {
    format!("已记住词条：{}", targets.join("、"))
}

/// Spawn a non-blocking background watcher after a successful external paste.
///
/// Uses `tauri::async_runtime::spawn` (safe from any thread) and bumps a monotonic
/// generation counter so a new paste immediately cancels any earlier watch window.
pub fn schedule_post_insert_watch(
    app_handle: AppHandle,
    inserted_text: String,
    app_name: Option<String>,
) {
    let trimmed = inserted_text.trim();
    if trimmed.is_empty() || trimmed.chars().count() > MAX_WATCHED_INSERT_CHARS {
        return;
    }
    if is_self_app_name(app_name.as_deref()) {
        return;
    }

    let generation = WATCH_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;

    tauri::async_runtime::spawn(async move {
        run_post_insert_watch(app_handle, inserted_text, app_name, generation).await;
    });
}

fn is_current_generation(generation: u64) -> bool {
    WATCH_GENERATION.load(Ordering::SeqCst) == generation
}

async fn capture_snapshot_blocking() -> std::result::Result<EditableSnapshot, SnapshotStatus> {
    match tokio::task::spawn_blocking(ax_snapshot::snapshot_focused_editor).await {
        Ok(res) => res,
        Err(_) => Err(SnapshotStatus::NativeUnavailable),
    }
}

async fn run_post_insert_watch(
    app_handle: AppHandle,
    inserted_text: String,
    app_name: Option<String>,
    generation: u64,
) {
    // 1. Wait briefly for the pasted text to land in the target editor's AX tree.
    tokio::time::sleep(Duration::from_millis(BASELINE_DELAY_MS)).await;
    if !is_current_generation(generation) {
        return;
    }

    // 2. Capture post-insert baseline snapshot (with one short retry for slower apps).
    let mut session = None;
    for attempt in 0..2 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(BASELINE_RETRY_DELAY_MS)).await;
            if !is_current_generation(generation) {
                return;
            }
        }
        match capture_snapshot_blocking().await {
            Ok(baseline) => {
                if let Some(ws) = WatchSession::new(baseline, &inserted_text, Instant::now()) {
                    session = Some(ws);
                    break;
                }
            }
            Err(status) => {
                debug!(
                    "[PostInsertLearn] Baseline snapshot unavailable for app {:?}: {}",
                    app_name,
                    status.code()
                );
                return;
            }
        }
    }

    let mut session = match session {
        Some(ws) => ws,
        None => {
            debug!(
                "[PostInsertLearn] Could not anchor inserted text in baseline snapshot for app {:?}",
                app_name
            );
            return;
        }
    };

    // 3. Poll within the bounded watch window until stable edit or abort.
    let (original_fragment, edited_fragment) = loop {
        tokio::time::sleep(Duration::from_millis(POLL_INTERVAL_MS)).await;
        if !is_current_generation(generation) {
            return;
        }

        let sample = capture_snapshot_blocking().await;
        if !is_current_generation(generation) {
            return;
        }

        match session.step(sample, Instant::now()) {
            PollDecision::Continue => continue,
            PollDecision::Abort(reason) => {
                debug!(
                    "[PostInsertLearn] Watch ended for app {:?}: {}",
                    app_name, reason
                );
                return;
            }
            PollDecision::Evaluate {
                original_fragment,
                edited_fragment,
            } => break (original_fragment, edited_fragment),
        }
    };

    // 4. Filter and extract 1~2 plausible word-level corrections.
    let corrections = extract_plausible_corrections(&original_fragment, &edited_fragment);
    if corrections.is_empty() {
        debug!(
            "[PostInsertLearn] No plausible word-level corrections extracted for app {:?}",
            app_name
        );
        return;
    }

    // 5. Persist via HotwordManager and build undoable rollback spec.
    let Some(hm) = app_handle.try_state::<Arc<HistoryManager>>() else {
        warn!("[PostInsertLearn] HistoryManager state unavailable; skipping hotword write");
        return;
    };
    let db_path = hm.db_path.clone();
    let diffs_for_db = corrections.clone();

    let undo_spec =
        match tokio::task::spawn_blocking(move || apply_corrections_to_db(&db_path, &diffs_for_db))
            .await
        {
            Ok(Ok(Some(spec))) => spec,
            Ok(Ok(None)) => return,
            Ok(Err(e)) => {
                warn!(
                    "[PostInsertLearn] Failed to persist auto-learned hotwords: {}",
                    e
                );
                return;
            }
            Err(e) => {
                warn!("[PostInsertLearn] Blocking DB task failed: {}", e);
                return;
            }
        };

    let targets = undo_spec.learned_targets();
    if targets.is_empty() {
        return;
    }

    let token = register_undo_spec(undo_spec);
    info!(
        "[PostInsertLearn] Auto-learned {} hotword(s) from post-insert edit in {:?}: {:?} (token={})",
        targets.len(),
        app_name,
        targets,
        token
    );

    let _ = app_handle.emit("hotwords-updated", ());

    // 6. Surface lightweight undoable overlay toast.
    let title = format_learned_notice_title(&targets);
    let toast = OverlayNotice::info(title).with_action(NoticeAction {
        label: "撤销".to_string(),
        command: "undo_post_insert_hotword".to_string(),
        token,
    });
    notices::show_overlay_info(&app_handle, toast);
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn make_snapshot(
        role: &str,
        element_id: &str,
        full_text: &str,
        cursor_char: usize,
        is_composing: bool,
    ) -> EditableSnapshot {
        EditableSnapshot {
            role: role.to_string(),
            element_id: element_id.to_string(),
            full_text: full_text.to_string(),
            selection_location_utf16: cursor_char as i64,
            selection_length_utf16: 0,
            cursor_char,
            is_composing,
        }
    }

    fn init_test_hotword_db(path: &Path) {
        let conn = Connection::open(path).expect("open temp db");
        conn.execute_batch(
            r#"
            CREATE TABLE hotwords (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                target TEXT NOT NULL UNIQUE,
                originals TEXT NOT NULL DEFAULT '[]',
                force_replace_originals TEXT NOT NULL DEFAULT '[]',
                category TEXT NOT NULL DEFAULT 'term',
                scenarios TEXT NOT NULL DEFAULT '["work","casual"]',
                confidence REAL NOT NULL DEFAULT 0.5,
                user_override BOOLEAN NOT NULL DEFAULT 0,
                use_count INTEGER NOT NULL DEFAULT 0,
                recent_use_count INTEGER NOT NULL DEFAULT 0,
                app_usage_stats TEXT NOT NULL DEFAULT '{}',
                scenario_usage_stats TEXT NOT NULL DEFAULT '{}',
                last_used_at INTEGER,
                false_positive_count INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                status TEXT NOT NULL DEFAULT 'active',
                source TEXT NOT NULL DEFAULT 'manual'
            );
            "#,
        )
        .expect("create hotwords table");
    }

    // ── Guard 1: Same-Origin Focus ──────────────────────────────────────

    #[test]
    fn same_origin_requires_matching_non_empty_element_id_and_role() {
        let base = make_snapshot("AXTextArea", "00001234abcd", "hello", 5, false);
        let same = make_snapshot("AXTextArea", "00001234abcd", "hello world", 11, false);
        let diff_id = make_snapshot("AXTextArea", "00009999ffff", "hello", 5, false);
        let diff_role = make_snapshot("AXTextField", "00001234abcd", "hello", 5, false);
        let empty_id = make_snapshot("AXTextArea", "", "hello", 5, false);

        assert!(is_same_focus_origin(&base, &same));
        assert!(!is_same_focus_origin(&base, &diff_id));
        assert!(!is_same_focus_origin(&base, &diff_role));
        assert!(!is_same_focus_origin(&base, &empty_id));
        assert!(!is_same_focus_origin(&empty_id, &empty_id));
    }

    // ── Guard 2: IME Composition Exclusion ──────────────────────────────

    #[test]
    fn ime_composing_defers_sampling_and_never_learns_pinyin() {
        let t0 = Instant::now();
        let baseline = make_snapshot("AXTextArea", "elem-1", "我用了维特写代码", 8, false);
        let mut session = WatchSession::new(baseline, "我用了维特写代码", t0).expect("session");

        // User deletes "维特" and starts typing Pinyin "vite" while composing.
        let composing_sample = make_snapshot("AXTextArea", "elem-1", "我用了vite写代码", 7, true);
        assert_eq!(
            session.step(
                Ok(composing_sample.clone()),
                t0 + Duration::from_millis(400)
            ),
            PollDecision::Continue
        );
        // Even 2 seconds later while still composing, must NEVER evaluate raw Pinyin.
        assert_eq!(
            session.step(Ok(composing_sample), t0 + Duration::from_millis(2400)),
            PollDecision::Continue
        );

        // User commits final term "Vite" (is_composing = false).
        let committed = make_snapshot("AXTextArea", "elem-1", "我用了Vite写代码", 7, false);
        assert_eq!(
            session.step(Ok(committed.clone()), t0 + Duration::from_millis(2600)),
            PollDecision::Continue
        );
        // Before 1.2s stability quiet period elapses, keep waiting.
        assert_eq!(
            session.step(Ok(committed.clone()), t0 + Duration::from_millis(3500)),
            PollDecision::Continue
        );
        // After 1.2s quiet period, evaluate!
        assert_eq!(
            session.step(Ok(committed), t0 + Duration::from_millis(3850)),
            PollDecision::Evaluate {
                original_fragment: "我用了维特写代码".to_string(),
                edited_fragment: "我用了Vite写代码".to_string(),
            }
        );
    }

    #[test]
    fn watch_session_aborts_on_focus_switch_or_timeout() {
        let t0 = Instant::now();
        let baseline = make_snapshot("AXTextArea", "elem-1", "hello wrold", 11, false);
        let mut session = WatchSession::new(baseline, "hello wrold", t0).expect("session");

        // Switched to another input box
        let other = make_snapshot("AXTextArea", "elem-2", "hello world", 11, false);
        assert_eq!(
            session.step(Ok(other), t0 + Duration::from_millis(500)),
            PollDecision::Abort("focus_changed")
        );

        // Timeout past 8s
        let baseline2 = make_snapshot("AXTextArea", "elem-1", "hello wrold", 11, false);
        let mut session2 = WatchSession::new(baseline2.clone(), "hello wrold", t0).expect("s2");
        assert_eq!(
            session2.step(Ok(baseline2), t0 + WATCH_MAX_DURATION),
            PollDecision::Abort("watch_timeout")
        );
    }

    // ── Fragment Window Location & Extraction ───────────────────────────

    #[test]
    fn locate_inserted_span_picks_occurrence_nearest_caret() {
        // Same phrase appears twice; caret is right after the second occurrence.
        let text = "hello wrold and then hello wrold";
        let snap = make_snapshot("AXTextArea", "elem-1", text, text.chars().count(), false);
        let span = locate_inserted_span(&snap, "hello wrold").expect("span");
        assert_eq!(
            span,
            TextSpan {
                start_char: 21,
                end_char: 32
            }
        );
    }

    #[test]
    fn extract_edited_fragment_isolates_inserted_span_and_rejects_unrelated_edits() {
        let baseline = "前文很长。我用了维特写代码。后文很长。";
        let span = TextSpan {
            start_char: 5,
            end_char: 14, // "我用了维特写代码。"
        };

        // Localized edit inside inserted span succeeds
        let edited_inside = "前文很长。我用了Vite写代码。后文很长。";
        let (orig, edit) =
            extract_edited_fragment(baseline, span, edited_inside).expect("inside fragment");
        assert_eq!(orig, "我用了维特写代码。");
        assert_eq!(edit, "我用了Vite写代码。");

        // Unrelated edit far earlier in prefix is rejected
        let edited_prefix = "修改了。我用了维特写代码。后文很长。";
        assert!(extract_edited_fragment(baseline, span, edited_prefix).is_none());

        // Unrelated edit far later in suffix is rejected
        let edited_suffix = "前文很长。我用了维特写代码。后文变了。";
        assert!(extract_edited_fragment(baseline, span, edited_suffix).is_none());
    }

    // ── Guard 3: Plausible Correction & Diff Extraction ─────────────────

    #[test]
    fn plausible_correction_rejects_clear_massive_rewrite_and_large_paste() {
        // Cleared text
        assert!(!is_plausible_correction("我用了维特写代码", ""));
        assert!(!is_plausible_correction("我用了维特写代码", "   "));

        // Large paste appended/replaced
        assert!(!is_plausible_correction(
            "hello wrold",
            "hello world and here is a huge pasted paragraph that is way too long to be a word fix"
        ));

        // Wholesale rewrite of a long sentence
        assert!(!is_plausible_correction(
            "今天下午三点在会议室讨论下个季度的产品路线图",
            "明天上午十点去楼下咖啡馆和客户聊合同细节"
        ));

        // Pure append without changing original words
        assert!(!is_plausible_correction(
            "我今天去了公园",
            "我今天去了公园，很开心"
        ));
    }

    #[test]
    fn extract_plausible_corrections_handles_single_and_double_term_fixes() {
        // English typo / term fix
        let diffs = extract_plausible_corrections("open vo type now", "open Votype now");
        assert_eq!(
            diffs,
            vec![WordDiff {
                original: "vo type".to_string(),
                corrected: "Votype".to_string(),
            }]
        );

        // CJK -> English technical term
        let diffs =
            extract_plausible_corrections("我用了维特和克劳德写代码", "我用了Vite和Claude写代码");
        assert_eq!(
            diffs,
            vec![
                WordDiff {
                    original: "维特".to_string(),
                    corrected: "Vite".to_string(),
                },
                WordDiff {
                    original: "克劳德".to_string(),
                    corrected: "Claude".to_string(),
                },
            ]
        );
    }

    #[test]
    fn extract_plausible_corrections_filters_punctuation_whitespace_numbers_and_overlong() {
        // Pure punctuation edit
        assert!(extract_plausible_corrections("你好，世界", "你好。世界").is_empty());

        // Pure whitespace edit
        assert!(extract_plausible_corrections("hello world", "hello   world").is_empty());

        // Pure numeric edit
        assert!(
            extract_plausible_corrections("version 2025 release", "version 2026 release")
                .is_empty()
        );

        // Single-char grammar tweak (e.g. 的 -> 得)
        assert!(extract_plausible_corrections("跑的很快", "跑得很快").is_empty());

        // Too many scattered edits (>2 diffs)
        assert!(
            extract_plausible_corrections("alpha beta gamma delta", "one two three delta")
                .is_empty()
        );

        // Overlong single replacement (>24 chars)
        assert!(extract_plausible_corrections(
            "use foo here",
            "use supercalifragilisticexpialidocious here"
        )
        .is_empty());
    }

    // ── Hotword DB Persistence & Precise Undo Rollback ──────────────────

    #[test]
    fn apply_and_undo_newly_created_hotword_deletes_row() {
        let dir = tempdir().expect("tempdir");
        let db_path = dir.path().join("hotwords.db");
        init_test_hotword_db(&db_path);

        let diffs = vec![WordDiff {
            original: "维特".to_string(),
            corrected: "Vite".to_string(),
        }];
        let spec = apply_corrections_to_db(&db_path, &diffs)
            .expect("apply")
            .expect("spec");

        assert_eq!(spec.learned_targets(), vec!["Vite".to_string()]);
        assert!(matches!(spec.entries[0], UndoEntry::Created { .. }));

        let manager = HotwordManager::new(db_path.clone());
        let rows = manager.get_all().expect("get_all");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].target, "Vite");
        assert_eq!(rows[0].originals, vec!["维特".to_string()]);
        assert_eq!(rows[0].source, "auto_learned");

        rollback_undo_spec(&spec).expect("rollback");
        assert!(manager.get_all().expect("get_all after undo").is_empty());
    }

    #[test]
    fn apply_and_undo_appended_original_restores_exact_previous_state() {
        let dir = tempdir().expect("tempdir");
        let db_path = dir.path().join("hotwords.db");
        init_test_hotword_db(&db_path);

        let manager = HotwordManager::new(db_path.clone());
        let existing = manager
            .add(
                "Votype".to_string(),
                vec!["vo type".to_string()],
                vec![],
                None,
                None,
            )
            .expect("seed hotword");
        assert_eq!(existing.use_count, 0);
        assert!(!existing.user_override);
        assert_eq!(existing.last_used_at, None);

        // Learn a brand-new misrecognition alias "窝太普" -> "Votype"
        let diffs = vec![WordDiff {
            original: "窝太普".to_string(),
            corrected: "Votype".to_string(),
        }];
        let spec = apply_corrections_to_db(&db_path, &diffs)
            .expect("apply")
            .expect("spec");
        assert!(matches!(
            spec.entries[0],
            UndoEntry::AppendedOriginal { .. }
        ));

        let after_learn = manager.get_all().expect("after learn");
        assert_eq!(after_learn.len(), 1);
        assert_eq!(
            after_learn[0].originals,
            vec!["vo type".to_string(), "窝太普".to_string()]
        );
        assert_eq!(after_learn[0].use_count, 1);

        // Undo must remove "窝太普", restore use_count=0, user_override=false, last_used_at=None
        rollback_undo_spec(&spec).expect("rollback");
        let after_undo = manager.get_all().expect("after undo");
        assert_eq!(after_undo.len(), 1);
        assert_eq!(after_undo[0].originals, vec!["vo type".to_string()]);
        assert_eq!(after_undo[0].use_count, 0);
        assert!(!after_undo[0].user_override);
        assert_eq!(after_undo[0].last_used_at, None);
    }

    #[test]
    fn apply_and_undo_existing_original_decrements_use_count() {
        let dir = tempdir().expect("tempdir");
        let db_path = dir.path().join("hotwords.db");
        init_test_hotword_db(&db_path);

        let manager = HotwordManager::new(db_path.clone());
        let seeded = manager
            .add(
                "Votype".to_string(),
                vec!["vo type".to_string()],
                vec![],
                None,
                None,
            )
            .expect("seed");
        manager.adjust_use_count(seeded.id, 3).expect("bump count");

        let diffs = vec![WordDiff {
            original: "vo type".to_string(),
            corrected: "Votype".to_string(),
        }];
        let spec = apply_corrections_to_db(&db_path, &diffs)
            .expect("apply")
            .expect("spec");
        assert!(matches!(
            spec.entries[0],
            UndoEntry::IncrementedCount { .. }
        ));

        let after_learn = manager.get_all().expect("after learn");
        assert_eq!(after_learn[0].use_count, 4);

        rollback_undo_spec(&spec).expect("rollback");
        let after_undo = manager.get_all().expect("after undo");
        assert_eq!(after_undo[0].use_count, 3);
        assert_eq!(after_undo[0].last_used_at, None);
    }

    #[test]
    fn undo_token_store_enforces_ttl_and_single_use() {
        let dir = tempdir().expect("tempdir");
        let db_path = dir.path().join("hotwords.db");
        let t0 = Instant::now();

        let mut store = UndoTokenStore::default();
        store.insert(
            "tok-1".to_string(),
            UndoSpec {
                db_path: db_path.clone(),
                entries: vec![],
                created_at: t0,
            },
            t0,
        );

        // Single-use: first take succeeds, second returns None
        assert!(store
            .take_valid("tok-1", t0 + Duration::from_secs(5))
            .is_some());
        assert!(store
            .take_valid("tok-1", t0 + Duration::from_secs(5))
            .is_none());

        // TTL expiration
        store.insert(
            "tok-expired".to_string(),
            UndoSpec {
                db_path,
                entries: vec![],
                created_at: t0,
            },
            t0,
        );
        assert!(store
            .take_valid("tok-expired", t0 + UNDO_TOKEN_TTL + Duration::from_secs(1))
            .is_none());

        // Capacity cap evicts oldest entry
        let mut cap_store = UndoTokenStore::default();
        for idx in 0..(UNDO_TOKEN_CAPACITY + 3) {
            let ts = t0 + Duration::from_millis(idx as u64);
            cap_store.insert(
                format!("tok-{}", idx),
                UndoSpec {
                    db_path: dir.path().join("hotwords.db"),
                    entries: vec![],
                    created_at: ts,
                },
                ts,
            );
        }
        assert!(cap_store.items.len() <= UNDO_TOKEN_CAPACITY);
        assert!(cap_store
            .take_valid("tok-0", t0 + Duration::from_secs(1))
            .is_none());
        assert!(cap_store
            .take_valid(
                &format!("tok-{}", UNDO_TOKEN_CAPACITY + 2),
                t0 + Duration::from_secs(1)
            )
            .is_some());
    }

    #[test]
    fn format_title_and_self_app_guard() {
        assert_eq!(
            format_learned_notice_title(&["Vite".to_string()]),
            "已记住词条：Vite"
        );
        assert_eq!(
            format_learned_notice_title(&["Vite".to_string(), "Claude".to_string()]),
            "已记住词条：Vite、Claude"
        );
        assert!(is_self_app_name(Some("Votype")));
        assert!(is_self_app_name(Some(" votype ")));
        assert!(!is_self_app_name(Some("Cursor")));
        assert!(!is_self_app_name(None));
    }
}
