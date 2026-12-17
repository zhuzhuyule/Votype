//! Pure Rust state machine for single-modifier (`fn`, `control`, `option`, `command`, `shift`),
//! double-tap modifier (`double_fn`, `double_control`, `double_option`, `double_command`,
//! `double_shift`), and `fn+<key>` chord shortcuts on macOS (and future cross-platform taps).

use std::time::{Duration, Instant};

/// Maximum gap between two clean taps of the same modifier key to count as a double-tap.
pub const DOUBLE_TAP_MAX_GAP: Duration = Duration::from_millis(380);
/// Maximum hold duration for a single tap in toggle/double-tap detection.
pub const CLEAN_TAP_MAX_HOLD: Duration = Duration::from_millis(480);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModifierKey {
    Fn,
    Control,
    LeftControl,
    RightControl,
    Option,
    LeftOption,
    RightOption,
    Command,
    LeftCommand,
    RightCommand,
    Shift,
    LeftShift,
    RightShift,
}

impl ModifierKey {
    pub fn as_token(self) -> &'static str {
        match self {
            Self::Fn => "fn",
            Self::Control => "control",
            Self::LeftControl => "left_control",
            Self::RightControl => "right_control",
            Self::Option => "option",
            Self::LeftOption => "left_option",
            Self::RightOption => "right_option",
            Self::Command => "command",
            Self::LeftCommand => "left_command",
            Self::RightCommand => "right_command",
            Self::Shift => "shift",
            Self::LeftShift => "left_shift",
            Self::RightShift => "right_shift",
        }
    }

    /// Returns the side-agnostic family token (e.g. `RightOption` -> `"option"`).
    pub fn generic(self) -> Self {
        match self {
            Self::Fn => Self::Fn,
            Self::Control | Self::LeftControl | Self::RightControl => Self::Control,
            Self::Option | Self::LeftOption | Self::RightOption => Self::Option,
            Self::Command | Self::LeftCommand | Self::RightCommand => Self::Command,
            Self::Shift | Self::LeftShift | Self::RightShift => Self::Shift,
        }
    }

    /// Returns true if a binding specifying `self` should trigger when `pressed` occurs.
    /// Generic bindings (e.g. `Control`) match both sides; side-specific bindings
    /// (e.g. `RightOption`) match only that exact physical side.
    pub fn matches(self, pressed: Self) -> bool {
        if self == pressed {
            return true;
        }
        matches!(
            (self, pressed),
            (Self::Control, Self::LeftControl | Self::RightControl)
                | (Self::Option, Self::LeftOption | Self::RightOption)
                | (Self::Command, Self::LeftCommand | Self::RightCommand)
                | (Self::Shift, Self::LeftShift | Self::RightShift)
        )
    }

    pub fn as_double_token(self) -> &'static str {
        match self {
            Self::Fn => "double_fn",
            Self::Control => "double_control",
            Self::LeftControl => "double_left_control",
            Self::RightControl => "double_right_control",
            Self::Option => "double_option",
            Self::LeftOption => "double_left_option",
            Self::RightOption => "double_right_option",
            Self::Command => "double_command",
            Self::LeftCommand => "double_left_command",
            Self::RightCommand => "double_right_command",
            Self::Shift => "double_shift",
            Self::LeftShift => "double_left_shift",
            Self::RightShift => "double_right_shift",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "fn" | "function" | "globe" | "🌐" => Some(Self::Fn),
            "ctrl" | "control" | "⌃" => Some(Self::Control),
            "left_control" | "left_ctrl" | "lctrl" => Some(Self::LeftControl),
            "right_control" | "right_ctrl" | "rctrl" => Some(Self::RightControl),
            "opt" | "option" | "alt" | "⌥" => Some(Self::Option),
            "left_option" | "left_opt" | "left_alt" | "lalt" => Some(Self::LeftOption),
            "right_option" | "right_opt" | "right_alt" | "ralt" => Some(Self::RightOption),
            "cmd" | "command" | "meta" | "super" | "win" | "⌘" => Some(Self::Command),
            "left_command" | "left_cmd" | "left_meta" | "left_win" => Some(Self::LeftCommand),
            "right_command" | "right_cmd" | "right_meta" | "right_win" => Some(Self::RightCommand),
            "shift" | "⇧" => Some(Self::Shift),
            "left_shift" | "lshift" => Some(Self::LeftShift),
            "right_shift" | "rshift" => Some(Self::RightShift),
            _ => None,
        }
    }
}

/// Standalone non-modifier keys handled natively via event tap (JIS language keys & extended F-keys).
pub fn is_native_solo_key(norm: &str) -> bool {
    matches!(
        norm,
        "eisuu" | "kana" | "f13" | "f14" | "f15" | "f16" | "f17" | "f18" | "f19" | "f20"
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeShortcutSpec {
    /// Single modifier key: works for both `toggle` (clean single tap) and `hold`/`smart`.
    SoloModifier(ModifierKey),
    /// Double-tap of a single modifier key (e.g. `double_control`, `double_right_option`).
    DoubleTapModifier(ModifierKey),
    /// Standalone special/extended key (e.g. `kana`, `eisuu`, `f13`..`f20`).
    SoloKey(String),
    /// Chord containing `fn` + optional other modifiers + a regular key (e.g. `fn+space`).
    FnChord {
        modifiers: Vec<ModifierKey>,
        key: String,
    },
}

/// Parses shortcut strings that require native `CGEventTap` handling rather than Carbon
/// `RegisterEventHotKey` (which cannot register solo modifiers, double-taps, or `fn` chords).
pub fn parse_native_shortcut(raw: &str) -> Option<NativeShortcutSpec> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return None;
    }

    // Double-tap syntax: `double_fn`, `double_control`, `double+control`, `fn+fn`, etc.
    if let Some(rest) = trimmed
        .strip_prefix("double_")
        .or_else(|| trimmed.strip_prefix("double+"))
        .or_else(|| trimmed.strip_prefix("double "))
    {
        if let Some(m) = ModifierKey::parse(rest) {
            return Some(NativeShortcutSpec::DoubleTapModifier(m));
        }
    }

    let parts: Vec<&str> = trimmed
        .split('+')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return None;
    }

    if parts.len() == 1 {
        if let Some(m) = ModifierKey::parse(parts[0]) {
            return Some(NativeShortcutSpec::SoloModifier(m));
        }
        let norm = normalize_regular_key(parts[0]);
        if is_native_solo_key(&norm) {
            return Some(NativeShortcutSpec::SoloKey(norm));
        }
        return None;
    }

    // e.g. `control+control` or `fn+fn`
    if parts.len() == 2 {
        if let (Some(a), Some(b)) = (ModifierKey::parse(parts[0]), ModifierKey::parse(parts[1])) {
            if a == b {
                return Some(NativeShortcutSpec::DoubleTapModifier(a));
            }
        }
    }

    // Chord with `fn` modifier (Carbon cannot bind `fn`)
    let mut mods = Vec::new();
    let mut regular_key: Option<String> = None;
    let mut has_fn = false;
    for part in parts {
        if let Some(m) = ModifierKey::parse(part) {
            if m == ModifierKey::Fn {
                has_fn = true;
            }
            if !mods.contains(&m) {
                mods.push(m);
            }
        } else if regular_key.is_none() {
            regular_key = Some(normalize_regular_key(part));
        } else {
            return None;
        }
    }

    if has_fn {
        if let Some(key) = regular_key {
            return Some(NativeShortcutSpec::FnChord {
                modifiers: mods,
                key,
            });
        }
    }

    None
}

pub fn is_native_tap_shortcut(raw: &str) -> bool {
    parse_native_shortcut(raw).is_some()
}

pub fn normalize_regular_key(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "spacebar" | " " => "space".to_string(),
        "return" => "enter".to_string(),
        "esc" => "escape".to_string(),
        other => other.to_string(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingRole {
    Dictate,
    Rewrite,
    PopupEdit,
    Assistant,
    PasteLast,
    OpenWorkbench,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeShortcutAction {
    DictateToggle,
    DictateHoldStart,
    DictateHoldStop,
    DictateHoldCancel,
    RewriteToggle,
    PopupEditToggle,
    AssistantToggle,
    PasteLast,
    OpenWorkbench,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DictateActivationMode {
    /// Hybrid smart mode: short tap (< hold_threshold_ms) locks hands-free recording until
    /// tapped again; long hold (>= hold_threshold_ms) acts as push-to-talk and stops on release.
    #[default]
    Smart,
    Toggle,
    Hold,
}

impl DictateActivationMode {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "hold" => Self::Hold,
            "toggle" => Self::Toggle,
            _ => Self::Smart,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct NativeBindingsConfig {
    pub dictate: Option<NativeShortcutSpec>,
    pub dictate_mode: DictateActivationMode,
    pub hold_threshold_ms: u64,
    pub rewrite: Option<NativeShortcutSpec>,
    pub popup_edit: Option<NativeShortcutSpec>,
    pub assistant: Option<NativeShortcutSpec>,
    pub paste_last: Option<NativeShortcutSpec>,
    pub open_workbench: Option<NativeShortcutSpec>,
}

impl NativeBindingsConfig {
    pub fn has_any(&self) -> bool {
        self.dictate.is_some()
            || self.rewrite.is_some()
            || self.popup_edit.is_some()
            || self.assistant.is_some()
            || self.paste_last.is_some()
            || self.open_workbench.is_some()
    }

    fn all_bindings(&self) -> [(BindingRole, Option<&NativeShortcutSpec>); 6] {
        [
            (BindingRole::Dictate, self.dictate.as_ref()),
            (BindingRole::Rewrite, self.rewrite.as_ref()),
            (BindingRole::PopupEdit, self.popup_edit.as_ref()),
            (BindingRole::Assistant, self.assistant.as_ref()),
            (BindingRole::PasteLast, self.paste_last.as_ref()),
            (BindingRole::OpenWorkbench, self.open_workbench.as_ref()),
        ]
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ActiveModifiers {
    pub fn_key: bool,
    pub control: bool,
    pub option: bool,
    pub command: bool,
    pub shift: bool,
    pub left_control: bool,
    pub right_control: bool,
    pub left_option: bool,
    pub right_option: bool,
    pub left_command: bool,
    pub right_command: bool,
    pub left_shift: bool,
    pub right_shift: bool,
}

impl ActiveModifiers {
    pub fn is_down(&self, m: ModifierKey) -> bool {
        match m {
            ModifierKey::Fn => self.fn_key,
            ModifierKey::Control => self.control || self.left_control || self.right_control,
            ModifierKey::LeftControl => self.left_control,
            ModifierKey::RightControl => self.right_control,
            ModifierKey::Option => self.option || self.left_option || self.right_option,
            ModifierKey::LeftOption => self.left_option,
            ModifierKey::RightOption => self.right_option,
            ModifierKey::Command => self.command || self.left_command || self.right_command,
            ModifierKey::LeftCommand => self.left_command,
            ModifierKey::RightCommand => self.right_command,
            ModifierKey::Shift => self.shift || self.left_shift || self.right_shift,
            ModifierKey::LeftShift => self.left_shift,
            ModifierKey::RightShift => self.right_shift,
        }
    }

    pub fn count(&self) -> usize {
        usize::from(self.fn_key)
            + usize::from(self.control || self.left_control || self.right_control)
            + usize::from(self.option || self.left_option || self.right_option)
            + usize::from(self.command || self.left_command || self.right_command)
            + usize::from(self.shift || self.left_shift || self.right_shift)
    }

    pub fn to_tokens(&self) -> Vec<&'static str> {
        let mut out = Vec::with_capacity(5);
        if self.fn_key {
            out.push("fn");
        }
        if self.left_control && !self.right_control {
            out.push("left_control");
        } else if self.right_control && !self.left_control {
            out.push("right_control");
        } else if self.control || self.left_control || self.right_control {
            out.push("control");
        }
        if self.left_option && !self.right_option {
            out.push("left_option");
        } else if self.right_option && !self.left_option {
            out.push("right_option");
        } else if self.option || self.left_option || self.right_option {
            out.push("option");
        }
        if self.left_command && !self.right_command {
            out.push("left_command");
        } else if self.right_command && !self.left_command {
            out.push("right_command");
        } else if self.command || self.left_command || self.right_command {
            out.push("command");
        }
        if self.left_shift && !self.right_shift {
            out.push("left_shift");
        } else if self.right_shift && !self.left_shift {
            out.push("right_shift");
        } else if self.shift || self.left_shift || self.right_shift {
            out.push("shift");
        }
        out
    }

    pub fn matches_exact(&self, required: &[ModifierKey]) -> bool {
        if self.count() != required.len() {
            return false;
        }
        required.iter().all(|m| self.is_down(*m))
    }
}

#[derive(Debug, Clone)]
struct SoloPressTracker {
    modifier: ModifierKey,
    down_at: Instant,
    dirty: bool,
    hold_started: bool,
    smart_started_from_idle: bool,
    smart_stop_on_clean_release: bool,
}

#[derive(Debug, Clone, Copy)]
struct FnChordHoldTracker {
    started_at: Instant,
    smart_mode: bool,
}

#[derive(Debug, Default)]
pub struct NativeShortcutEngine {
    prev_mods: ActiveModifiers,
    active_solo: Option<SoloPressTracker>,
    last_clean_tap: Option<(ModifierKey, Instant)>,
    fn_chord_hold_active: Option<FnChordHoldTracker>,
}

impl NativeShortcutEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn last_modifiers(&self) -> ActiveModifiers {
        self.prev_mods
    }

    pub fn reset(&mut self) {
        self.prev_mods = ActiveModifiers::default();
        self.active_solo = None;
        self.last_clean_tap = None;
        self.fn_chord_hold_active = None;
    }

    /// Processes a modifier change event. `changed_key` should be the exact physical modifier key
    /// that changed (`Some(ModifierKey::Fn)` only when physical Fn keycode changed, preventing
    /// arrow/F-key spurious `MaskSecondaryFn` triggers).
    pub fn on_modifier_changed(
        &mut self,
        now: Instant,
        changed_key: Option<ModifierKey>,
        new_mods: ActiveModifiers,
        is_recording: bool,
        cfg: &NativeBindingsConfig,
    ) -> Vec<NativeShortcutAction> {
        let mut actions = Vec::new();
        let mut prev = self.prev_mods;
        self.prev_mods = new_mods;

        let Some(mod_key) = changed_key else {
            return actions;
        };
        let was_down = prev.is_down(mod_key);
        let is_down = new_mods.is_down(mod_key);
        if was_down == is_down {
            // Self-heal stale modifier state (e.g. a KeyUp missed during sleep/tap reset):
            // if macOS reports a physical press of `mod_key` with `is_down == true` while no
            // solo press is currently active, treat it as a clean fresh press instead of dropping it.
            if is_down && self.active_solo.is_none() && new_mods.count() == 1 {
                prev = ActiveModifiers::default();
            } else {
                return actions;
            }
        }

        if is_down {
            // Another modifier was pressed while tracking a solo press -> mark dirty & cancel active start
            if let Some(ref mut solo) = self.active_solo {
                solo.dirty = true;
                if solo.hold_started || solo.smart_started_from_idle {
                    solo.hold_started = false;
                    solo.smart_started_from_idle = false;
                    actions.push(NativeShortcutAction::DictateHoldCancel);
                }
            } else if prev.count() == 0 && new_mods.count() == 1 {
                let mut hold_started = false;
                let mut smart_started_from_idle = false;
                let mut smart_stop_on_clean_release = false;

                if matches!(cfg.dictate, Some(NativeShortcutSpec::SoloModifier(m)) if m.matches(mod_key))
                {
                    match cfg.dictate_mode {
                        DictateActivationMode::Hold => {
                            hold_started = true;
                            actions.push(NativeShortcutAction::DictateHoldStart);
                        }
                        DictateActivationMode::Smart => {
                            if is_recording {
                                smart_stop_on_clean_release = true;
                            } else {
                                smart_started_from_idle = true;
                                actions.push(NativeShortcutAction::DictateHoldStart);
                            }
                        }
                        DictateActivationMode::Toggle => {}
                    }
                }
                self.active_solo = Some(SoloPressTracker {
                    modifier: mod_key,
                    down_at: now,
                    dirty: false,
                    hold_started,
                    smart_started_from_idle,
                    smart_stop_on_clean_release,
                });
            }
        } else {
            // Modifier released
            if let Some(solo) = self.active_solo.as_ref() {
                if solo.modifier == mod_key {
                    let solo = self.active_solo.take().unwrap();
                    let held = now.saturating_duration_since(solo.down_at);

                    if solo.smart_stop_on_clean_release {
                        self.last_clean_tap = None;
                        if !solo.dirty {
                            actions.push(NativeShortcutAction::DictateHoldStop);
                        }
                        return actions;
                    }

                    if solo.smart_started_from_idle {
                        self.last_clean_tap = None;
                        let threshold =
                            Duration::from_millis(cfg.hold_threshold_ms.clamp(120, 1200));
                        if solo.dirty {
                            actions.push(NativeShortcutAction::DictateHoldCancel);
                        } else if held >= threshold {
                            // Long hold (>= threshold) -> Push-to-Talk: stop & transcribe on release!
                            actions.push(NativeShortcutAction::DictateHoldStop);
                        }
                        // Short tap (< threshold) -> keep recording hands-free until tapped again!
                        return actions;
                    }

                    if solo.hold_started {
                        let threshold =
                            Duration::from_millis(cfg.hold_threshold_ms.clamp(80, 1200));
                        if solo.dirty || held < threshold {
                            actions.push(NativeShortcutAction::DictateHoldCancel);
                        } else {
                            actions.push(NativeShortcutAction::DictateHoldStop);
                        }
                        self.last_clean_tap = None;
                        return actions;
                    }

                    if !solo.dirty && held <= CLEAN_TAP_MAX_HOLD {
                        let is_double = self
                            .last_clean_tap
                            .map(|(last_mod, last_at)| {
                                (last_mod == mod_key || last_mod.generic() == mod_key.generic())
                                    && now.saturating_duration_since(last_at) <= DOUBLE_TAP_MAX_GAP
                            })
                            .unwrap_or(false);

                        if is_double {
                            let same_exact = self
                                .last_clean_tap
                                .map(|(last_mod, _)| last_mod == mod_key)
                                .unwrap_or(false);
                            self.last_clean_tap = None;
                            if let Some(act) =
                                Self::match_modifier_binding(cfg, mod_key, true, same_exact)
                            {
                                actions.push(act);
                                return actions;
                            }
                        } else {
                            self.last_clean_tap = Some((mod_key, now));
                        }

                        // Fire solo-modifier toggle only if there isn't a double-tap binding on the same key
                        let has_double_on_same_key = cfg.all_bindings().iter().any(|(_, spec)| {
                            matches!(spec, Some(NativeShortcutSpec::DoubleTapModifier(m)) if m.matches(mod_key))
                        });
                        if !has_double_on_same_key {
                            if let Some(act) =
                                Self::match_modifier_binding(cfg, mod_key, false, true)
                            {
                                actions.push(act);
                            }
                        }
                    } else {
                        self.last_clean_tap = None;
                    }
                } else if let Some(ref mut active) = self.active_solo {
                    active.dirty = true;
                }
            }
        }

        actions
    }

    /// Processes a regular (non-modifier) key down event.
    /// Always marks any pending solo-modifier press as dirty so `Ctrl+C`, `Cmd+V`, `Opt+Tab`, etc.
    /// NEVER trigger solo or double-tap modifier shortcuts!
    pub fn on_regular_key_down(
        &mut self,
        now: Instant,
        key_name: &str,
        mods: ActiveModifiers,
        is_recording: bool,
        cfg: &NativeBindingsConfig,
    ) -> Vec<NativeShortcutAction> {
        let mut actions = Vec::new();
        // Do NOT overwrite `self.prev_mods` here: on macOS, arrow keys, F-keys, and navigation
        // keys attach a synthetic `MaskSecondaryFn` flag on KeyDown without any matching
        // FlagsChanged KeyUp, which would poison `prev_mods.fn_key = true` and drop the next Fn press.
        self.last_clean_tap = None;

        if let Some(ref mut solo) = self.active_solo {
            solo.dirty = true;
            if solo.hold_started || solo.smart_started_from_idle {
                solo.hold_started = false;
                solo.smart_started_from_idle = false;
                actions.push(NativeShortcutAction::DictateHoldCancel);
            }
        }

        let norm_key = normalize_regular_key(key_name);
        for (role, spec_opt) in cfg.all_bindings() {
            let matched = match spec_opt {
                Some(NativeShortcutSpec::FnChord { modifiers, key }) => {
                    key == &norm_key && mods.matches_exact(modifiers)
                }
                Some(NativeShortcutSpec::SoloKey(key)) => key == &norm_key && mods.count() == 0,
                _ => false,
            };
            if matched {
                match role {
                    BindingRole::Dictate => match cfg.dictate_mode {
                        DictateActivationMode::Hold => {
                            if self.fn_chord_hold_active.is_none() {
                                self.fn_chord_hold_active = Some(FnChordHoldTracker {
                                    started_at: now,
                                    smart_mode: false,
                                });
                                actions.push(NativeShortcutAction::DictateHoldStart);
                            }
                        }
                        DictateActivationMode::Smart => {
                            if is_recording {
                                self.fn_chord_hold_active = None;
                                actions.push(NativeShortcutAction::DictateHoldStop);
                            } else if self.fn_chord_hold_active.is_none() {
                                self.fn_chord_hold_active = Some(FnChordHoldTracker {
                                    started_at: now,
                                    smart_mode: true,
                                });
                                actions.push(NativeShortcutAction::DictateHoldStart);
                            }
                        }
                        DictateActivationMode::Toggle => {
                            actions.push(NativeShortcutAction::DictateToggle);
                        }
                    },
                    BindingRole::Rewrite => actions.push(NativeShortcutAction::RewriteToggle),
                    BindingRole::PopupEdit => actions.push(NativeShortcutAction::PopupEditToggle),
                    BindingRole::Assistant => actions.push(NativeShortcutAction::AssistantToggle),
                    BindingRole::PasteLast => actions.push(NativeShortcutAction::PasteLast),
                    BindingRole::OpenWorkbench => actions.push(NativeShortcutAction::OpenWorkbench),
                }
                break;
            }
        }

        actions
    }

    /// Processes a regular key up event (finishes hold/smart mode for `fn+<key>` chords).
    pub fn on_regular_key_up(
        &mut self,
        now: Instant,
        key_name: &str,
        cfg: &NativeBindingsConfig,
    ) -> Vec<NativeShortcutAction> {
        let mut actions = Vec::new();
        let Some(tracker) = self.fn_chord_hold_active else {
            return actions;
        };
        let key_matches = match cfg.dictate.as_ref() {
            Some(NativeShortcutSpec::FnChord { key, .. })
            | Some(NativeShortcutSpec::SoloKey(key)) => key == &normalize_regular_key(key_name),
            _ => false,
        };
        if key_matches {
            self.fn_chord_hold_active = None;
            let threshold = Duration::from_millis(cfg.hold_threshold_ms.clamp(80, 1200));
            let held = now.saturating_duration_since(tracker.started_at);
            if tracker.smart_mode {
                if held >= threshold {
                    actions.push(NativeShortcutAction::DictateHoldStop);
                }
            } else if held < threshold {
                actions.push(NativeShortcutAction::DictateHoldCancel);
            } else {
                actions.push(NativeShortcutAction::DictateHoldStop);
            }
        }
        actions
    }

    fn match_modifier_binding(
        cfg: &NativeBindingsConfig,
        mod_key: ModifierKey,
        is_double: bool,
        same_exact_side: bool,
    ) -> Option<NativeShortcutAction> {
        for (role, spec_opt) in cfg.all_bindings() {
            let matched = match (spec_opt, is_double) {
                (Some(NativeShortcutSpec::DoubleTapModifier(m)), true) => {
                    if *m == m.generic() {
                        m.matches(mod_key)
                    } else {
                        same_exact_side && m.matches(mod_key)
                    }
                }
                (Some(NativeShortcutSpec::SoloModifier(m)), false) => {
                    if role == BindingRole::Dictate
                        && matches!(
                            cfg.dictate_mode,
                            DictateActivationMode::Hold | DictateActivationMode::Smart
                        )
                    {
                        false
                    } else {
                        m.matches(mod_key)
                    }
                }
                _ => false,
            };
            if matched {
                return Some(match role {
                    BindingRole::Dictate => NativeShortcutAction::DictateToggle,
                    BindingRole::Rewrite => NativeShortcutAction::RewriteToggle,
                    BindingRole::PopupEdit => NativeShortcutAction::PopupEditToggle,
                    BindingRole::Assistant => NativeShortcutAction::AssistantToggle,
                    BindingRole::PasteLast => NativeShortcutAction::PasteLast,
                    BindingRole::OpenWorkbench => NativeShortcutAction::OpenWorkbench,
                });
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_solo_double_and_fn_chord_shortcuts() {
        assert_eq!(
            parse_native_shortcut("fn"),
            Some(NativeShortcutSpec::SoloModifier(ModifierKey::Fn))
        );
        assert_eq!(
            parse_native_shortcut("control"),
            Some(NativeShortcutSpec::SoloModifier(ModifierKey::Control))
        );
        assert_eq!(
            parse_native_shortcut("double_control"),
            Some(NativeShortcutSpec::DoubleTapModifier(ModifierKey::Control))
        );
        assert_eq!(
            parse_native_shortcut("double_fn"),
            Some(NativeShortcutSpec::DoubleTapModifier(ModifierKey::Fn))
        );
        assert_eq!(
            parse_native_shortcut("fn+space"),
            Some(NativeShortcutSpec::FnChord {
                modifiers: vec![ModifierKey::Fn],
                key: "space".into()
            })
        );
        assert_eq!(parse_native_shortcut("option+space"), None);
        assert_eq!(
            parse_native_shortcut("right_option"),
            Some(NativeShortcutSpec::SoloModifier(ModifierKey::RightOption))
        );
        assert_eq!(
            parse_native_shortcut("double_right_command"),
            Some(NativeShortcutSpec::DoubleTapModifier(
                ModifierKey::RightCommand
            ))
        );
        assert_eq!(
            parse_native_shortcut("kana"),
            Some(NativeShortcutSpec::SoloKey("kana".into()))
        );
        assert_eq!(
            parse_native_shortcut("f13"),
            Some(NativeShortcutSpec::SoloKey("f13".into()))
        );
    }

    #[test]
    fn side_specific_right_option_ignores_left_option_and_triggers_on_right() {
        let cfg = NativeBindingsConfig {
            dictate: Some(NativeShortcutSpec::SoloModifier(ModifierKey::RightOption)),
            dictate_mode: DictateActivationMode::Toggle,
            hold_threshold_ms: 300,
            ..Default::default()
        };
        let mut engine = NativeShortcutEngine::new();
        let t0 = Instant::now();

        // Press & release Left Option -> must NOT trigger Right Option binding
        assert!(engine
            .on_modifier_changed(
                t0,
                Some(ModifierKey::LeftOption),
                ActiveModifiers {
                    option: true,
                    left_option: true,
                    ..Default::default()
                },
                false,
                &cfg,
            )
            .is_empty());
        assert!(engine
            .on_modifier_changed(
                t0 + Duration::from_millis(80),
                Some(ModifierKey::LeftOption),
                ActiveModifiers::default(),
                false,
                &cfg,
            )
            .is_empty());

        // Press & release Right Option -> MUST trigger
        assert!(engine
            .on_modifier_changed(
                t0 + Duration::from_millis(200),
                Some(ModifierKey::RightOption),
                ActiveModifiers {
                    option: true,
                    right_option: true,
                    ..Default::default()
                },
                false,
                &cfg,
            )
            .is_empty());
        let acts = engine.on_modifier_changed(
            t0 + Duration::from_millis(280),
            Some(ModifierKey::RightOption),
            ActiveModifiers::default(),
            false,
            &cfg,
        );
        assert_eq!(acts, vec![NativeShortcutAction::DictateToggle]);
    }

    #[test]
    fn solo_jis_kana_key_supports_smart_short_tap_and_long_hold() {
        let cfg = NativeBindingsConfig {
            dictate: Some(NativeShortcutSpec::SoloKey("kana".into())),
            dictate_mode: DictateActivationMode::Smart,
            hold_threshold_ms: 250,
            ..Default::default()
        };
        let mut engine = NativeShortcutEngine::new();
        let t0 = Instant::now();

        // Short tap (< 250ms) starts recording and keeps recording after release
        let start = engine.on_regular_key_down(t0, "kana", ActiveModifiers::default(), false, &cfg);
        assert_eq!(start, vec![NativeShortcutAction::DictateHoldStart]);
        let release_short = engine.on_regular_key_up(t0 + Duration::from_millis(100), "kana", &cfg);
        assert!(release_short.is_empty());

        // Second tap while recording stops cleanly
        let stop = engine.on_regular_key_down(
            t0 + Duration::from_millis(600),
            "kana",
            ActiveModifiers::default(),
            true,
            &cfg,
        );
        assert_eq!(stop, vec![NativeShortcutAction::DictateHoldStop]);
    }

    #[test]
    fn solo_fn_tap_triggers_toggle_and_arrow_key_never_triggers() {
        let cfg = NativeBindingsConfig {
            dictate: Some(NativeShortcutSpec::SoloModifier(ModifierKey::Fn)),
            dictate_mode: DictateActivationMode::Toggle,
            hold_threshold_ms: 300,
            ..Default::default()
        };
        let mut engine = NativeShortcutEngine::new();
        let t0 = Instant::now();

        let spurious = engine.on_modifier_changed(
            t0,
            None,
            ActiveModifiers {
                fn_key: true,
                ..Default::default()
            },
            false,
            &cfg,
        );
        assert!(spurious.is_empty());

        engine.reset();
        let a1 = engine.on_modifier_changed(
            t0,
            Some(ModifierKey::Fn),
            ActiveModifiers {
                fn_key: true,
                ..Default::default()
            },
            false,
            &cfg,
        );
        assert!(a1.is_empty());
        let a2 = engine.on_modifier_changed(
            t0 + Duration::from_millis(90),
            Some(ModifierKey::Fn),
            ActiveModifiers::default(),
            false,
            &cfg,
        );
        assert_eq!(a2, vec![NativeShortcutAction::DictateToggle]);
    }

    #[test]
    fn arrow_key_with_synthetic_fn_flag_never_blocks_subsequent_fn_smart_tap() {
        let cfg = NativeBindingsConfig {
            dictate: Some(NativeShortcutSpec::SoloModifier(ModifierKey::Fn)),
            dictate_mode: DictateActivationMode::Smart,
            hold_threshold_ms: 220,
            ..Default::default()
        };
        let mut engine = NativeShortcutEngine::new();
        let t0 = Instant::now();

        // macOS attaches synthetic MaskSecondaryFn on arrow KeyDown without any FlagsChanged KeyUp
        let arrow = engine.on_regular_key_down(
            t0,
            "down",
            ActiveModifiers {
                fn_key: true,
                ..Default::default()
            },
            false,
            &cfg,
        );
        assert!(arrow.is_empty());

        // Subsequent physical Fn short tap (< 220ms) MUST start recording and stay hands-free on release
        let start = engine.on_modifier_changed(
            t0 + Duration::from_millis(120),
            Some(ModifierKey::Fn),
            ActiveModifiers {
                fn_key: true,
                ..Default::default()
            },
            false,
            &cfg,
        );
        assert_eq!(start, vec![NativeShortcutAction::DictateHoldStart]);

        let release = engine.on_modifier_changed(
            t0 + Duration::from_millis(200),
            Some(ModifierKey::Fn),
            ActiveModifiers::default(),
            true,
            &cfg,
        );
        assert!(release.is_empty());
    }

    #[test]
    fn stale_fn_down_state_self_heals_on_next_physical_fn_press() {
        let cfg = NativeBindingsConfig {
            dictate: Some(NativeShortcutSpec::SoloModifier(ModifierKey::Fn)),
            dictate_mode: DictateActivationMode::Smart,
            hold_threshold_ms: 220,
            ..Default::default()
        };
        let mut engine = NativeShortcutEngine::new();
        let t0 = Instant::now();

        // Simulate a stray FlagsChanged without changed_key leaving prev_mods.fn_key = true
        let _ = engine.on_modifier_changed(
            t0,
            None,
            ActiveModifiers {
                fn_key: true,
                ..Default::default()
            },
            false,
            &cfg,
        );
        assert!(engine.last_modifiers().fn_key);

        // Next real physical Fn press must self-heal and immediately start recording
        let start = engine.on_modifier_changed(
            t0 + Duration::from_millis(100),
            Some(ModifierKey::Fn),
            ActiveModifiers {
                fn_key: true,
                ..Default::default()
            },
            false,
            &cfg,
        );
        assert_eq!(start, vec![NativeShortcutAction::DictateHoldStart]);
    }

    #[test]
    fn ctrl_c_never_triggers_solo_or_double_control() {
        let cfg = NativeBindingsConfig {
            dictate: Some(NativeShortcutSpec::SoloModifier(ModifierKey::Control)),
            dictate_mode: DictateActivationMode::Toggle,
            hold_threshold_ms: 300,
            ..Default::default()
        };
        let mut engine = NativeShortcutEngine::new();
        let t0 = Instant::now();

        let _ = engine.on_modifier_changed(
            t0,
            Some(ModifierKey::Control),
            ActiveModifiers {
                control: true,
                ..Default::default()
            },
            false,
            &cfg,
        );
        let _ = engine.on_regular_key_down(
            t0 + Duration::from_millis(40),
            "c",
            ActiveModifiers {
                control: true,
                ..Default::default()
            },
            false,
            &cfg,
        );
        let after_up = engine.on_modifier_changed(
            t0 + Duration::from_millis(120),
            Some(ModifierKey::Control),
            ActiveModifiers::default(),
            false,
            &cfg,
        );
        assert!(after_up.is_empty(), "Ctrl+C must NOT trigger solo Control");
    }

    #[test]
    fn double_tap_control_triggers_on_second_clean_tap() {
        let cfg = NativeBindingsConfig {
            dictate: Some(NativeShortcutSpec::DoubleTapModifier(ModifierKey::Control)),
            dictate_mode: DictateActivationMode::Toggle,
            hold_threshold_ms: 300,
            ..Default::default()
        };
        let mut engine = NativeShortcutEngine::new();
        let t0 = Instant::now();

        assert!(engine
            .on_modifier_changed(
                t0,
                Some(ModifierKey::Control),
                ActiveModifiers {
                    control: true,
                    ..Default::default()
                },
                false,
                &cfg
            )
            .is_empty());
        assert!(engine
            .on_modifier_changed(
                t0 + Duration::from_millis(60),
                Some(ModifierKey::Control),
                ActiveModifiers::default(),
                false,
                &cfg
            )
            .is_empty());

        assert!(engine
            .on_modifier_changed(
                t0 + Duration::from_millis(180),
                Some(ModifierKey::Control),
                ActiveModifiers {
                    control: true,
                    ..Default::default()
                },
                false,
                &cfg
            )
            .is_empty());
        let acts = engine.on_modifier_changed(
            t0 + Duration::from_millis(240),
            Some(ModifierKey::Control),
            ActiveModifiers::default(),
            false,
            &cfg,
        );
        assert_eq!(acts, vec![NativeShortcutAction::DictateToggle]);
    }

    #[test]
    fn hold_fn_starts_on_down_and_stops_after_threshold() {
        let cfg = NativeBindingsConfig {
            dictate: Some(NativeShortcutSpec::SoloModifier(ModifierKey::Fn)),
            dictate_mode: DictateActivationMode::Hold,
            hold_threshold_ms: 300,
            ..Default::default()
        };
        let mut engine = NativeShortcutEngine::new();
        let t0 = Instant::now();

        let down = engine.on_modifier_changed(
            t0,
            Some(ModifierKey::Fn),
            ActiveModifiers {
                fn_key: true,
                ..Default::default()
            },
            false,
            &cfg,
        );
        assert_eq!(down, vec![NativeShortcutAction::DictateHoldStart]);

        let up_long = engine.on_modifier_changed(
            t0 + Duration::from_millis(600),
            Some(ModifierKey::Fn),
            ActiveModifiers::default(),
            true,
            &cfg,
        );
        assert_eq!(up_long, vec![NativeShortcutAction::DictateHoldStop]);
    }

    #[test]
    fn smart_fn_short_tap_locks_handsfree_and_long_hold_stops_on_release() {
        let cfg = NativeBindingsConfig {
            dictate: Some(NativeShortcutSpec::SoloModifier(ModifierKey::Fn)),
            dictate_mode: DictateActivationMode::Smart,
            hold_threshold_ms: 300,
            ..Default::default()
        };
        let mut engine = NativeShortcutEngine::new();
        let t0 = Instant::now();

        // 1. Short tap (< 300ms): starts on down, stays recording hands-free on release
        let down1 = engine.on_modifier_changed(
            t0,
            Some(ModifierKey::Fn),
            ActiveModifiers {
                fn_key: true,
                ..Default::default()
            },
            false,
            &cfg,
        );
        assert_eq!(down1, vec![NativeShortcutAction::DictateHoldStart]);
        let up_short = engine.on_modifier_changed(
            t0 + Duration::from_millis(120),
            Some(ModifierKey::Fn),
            ActiveModifiers::default(),
            true,
            &cfg,
        );
        assert!(up_short.is_empty());

        // Second clean tap while recording -> stops recording!
        let _ = engine.on_modifier_changed(
            t0 + Duration::from_millis(900),
            Some(ModifierKey::Fn),
            ActiveModifiers {
                fn_key: true,
                ..Default::default()
            },
            true,
            &cfg,
        );
        let stop_tap = engine.on_modifier_changed(
            t0 + Duration::from_millis(980),
            Some(ModifierKey::Fn),
            ActiveModifiers::default(),
            true,
            &cfg,
        );
        assert_eq!(stop_tap, vec![NativeShortcutAction::DictateHoldStop]);

        // 2. Long hold (>= 300ms): starts on down, stops immediately on release
        let t1 = t0 + Duration::from_secs(2);
        let down2 = engine.on_modifier_changed(
            t1,
            Some(ModifierKey::Fn),
            ActiveModifiers {
                fn_key: true,
                ..Default::default()
            },
            false,
            &cfg,
        );
        assert_eq!(down2, vec![NativeShortcutAction::DictateHoldStart]);
        let up_long = engine.on_modifier_changed(
            t1 + Duration::from_millis(650),
            Some(ModifierKey::Fn),
            ActiveModifiers::default(),
            true,
            &cfg,
        );
        assert_eq!(up_long, vec![NativeShortcutAction::DictateHoldStop]);
    }
}
