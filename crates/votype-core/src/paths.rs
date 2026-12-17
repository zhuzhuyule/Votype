use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Canonical application data directory identifier (`com.votype.app`).
pub const APP_BUNDLE_ID: &str = "com.votype.app";
/// Backwards-compatible alias kept for callers referencing the v2 bundle constant.
pub const NEXT_BUNDLE_ID: &str = APP_BUNDLE_ID;
/// Legacy v1 application data directory identifier (same folder; v1 files use `history.db` / `settings_store.json`).
pub const LEGACY_BUNDLE_ID: &str = "com.votype.app";
/// Pre-release v2 preview directory identifier for non-destructive one-time adoption.
const PRERELEASE_NEXT_BUNDLE_ID: &str = "com.votype.next";

/// Canonical directory layout for Votype v2 with optional read-only fallback
/// to legacy v1 shared asset directories (`models/`, `recordings/`, `skills/`).
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub legacy_data_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetOrigin {
    Next,
    LegacyShared,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAsset {
    pub relative_name: String,
    pub path: PathBuf,
    pub origin: AssetOrigin,
    pub size_bytes: u64,
}

impl AppPaths {
    pub fn new(data_dir: PathBuf, legacy_data_dir: Option<PathBuf>) -> Self {
        Self {
            data_dir,
            legacy_data_dir,
        }
    }

    pub fn system_default() -> Self {
        let base = default_app_support_dir();
        let data_dir = base.join(APP_BUNDLE_ID);
        let legacy = base.join(LEGACY_BUNDLE_ID);
        Self {
            data_dir,
            legacy_data_dir: legacy.exists().then_some(legacy),
        }
    }

    /// One-time non-destructive adoption from pre-release `com.votype.next` into `com.votype.app`
    /// when `com.votype.app/votype.db` is absent or 0 bytes (never overwrites v1 `history.db` or `settings_store.json`).
    pub fn adopt_prerelease_next_if_needed(&self) -> std::io::Result<bool> {
        let Some(parent) = self.data_dir.parent() else {
            return Ok(false);
        };
        if self.data_dir.file_name().and_then(|s| s.to_str()) != Some(APP_BUNDLE_ID) {
            return Ok(false);
        }
        let prerelease_dir = parent.join(PRERELEASE_NEXT_BUNDLE_ID);
        let src_db = prerelease_dir.join("votype.db");
        let src_db_len = std::fs::metadata(&src_db).map(|m| m.len()).unwrap_or(0);
        if src_db_len == 0 {
            return Ok(false);
        }
        let dst_db = self.db_path();
        let dst_db_len = std::fs::metadata(&dst_db).map(|m| m.len()).unwrap_or(0);
        if dst_db_len > 0 {
            return Ok(false);
        }

        self.ensure_next_dirs()?;
        std::fs::copy(&src_db, &dst_db)?;
        for suffix in ["-wal", "-shm"] {
            let src_side = prerelease_dir.join(format!("votype.db{suffix}"));
            let dst_side = self.data_dir.join(format!("votype.db{suffix}"));
            if src_side.is_file() {
                let _ = std::fs::copy(&src_side, &dst_side);
            }
        }
        let src_settings = prerelease_dir.join("settings.json");
        let dst_settings = self.settings_path();
        if src_settings.is_file() && !dst_settings.is_file() {
            let _ = std::fs::copy(&src_settings, &dst_settings);
        }
        for sub in ["recordings", "models", "skills"] {
            let src_sub = prerelease_dir.join(sub);
            let dst_sub = self.data_dir.join(sub);
            if let Ok(entries) = std::fs::read_dir(&src_sub) {
                let _ = std::fs::create_dir_all(&dst_sub);
                for entry in entries.flatten() {
                    let src_item = entry.path();
                    let dst_item = dst_sub.join(entry.file_name());
                    if src_item.is_file() && !dst_item.exists() {
                        let _ = std::fs::copy(&src_item, &dst_item);
                    }
                }
            }
        }
        Ok(true)
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("votype.db")
    }

    pub fn settings_path(&self) -> PathBuf {
        self.data_dir.join("settings.json")
    }

    pub fn models_dir(&self) -> PathBuf {
        self.data_dir.join("models")
    }

    pub fn recordings_dir(&self) -> PathBuf {
        self.data_dir.join("recordings")
    }

    pub fn skills_dir(&self) -> PathBuf {
        self.data_dir.join("skills")
    }

    pub fn legacy_history_db(&self) -> Option<PathBuf> {
        self.legacy_data_dir
            .as_ref()
            .map(|d| d.join("history.db"))
            .filter(|p| p.is_file())
    }

    pub fn legacy_settings_store(&self) -> Option<PathBuf> {
        self.legacy_data_dir
            .as_ref()
            .map(|d| d.join("settings_store.json"))
            .filter(|p| p.is_file())
    }

    pub fn ensure_next_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(self.models_dir())?;
        std::fs::create_dir_all(self.recordings_dir())?;
        std::fs::create_dir_all(self.skills_dir())?;
        Ok(())
    }

    /// Zero-copy asset resolver: checks `data_dir/<subdir>/<name>` first,
    /// then falls back read-only to `legacy_data_dir/<subdir>/<name>` when distinct.
    pub fn resolve_shared_asset(&self, subdir: &str, name: &str) -> Option<ResolvedAsset> {
        let next_path = self.data_dir.join(subdir).join(name);
        if next_path.exists() {
            return Some(ResolvedAsset {
                relative_name: name.to_string(),
                size_bytes: entry_size(&next_path),
                path: next_path,
                origin: AssetOrigin::Next,
            });
        }
        if let Some(legacy_root) = &self.legacy_data_dir {
            if legacy_root != &self.data_dir {
                let legacy_path = legacy_root.join(subdir).join(name);
                if legacy_path.exists() {
                    return Some(ResolvedAsset {
                        relative_name: name.to_string(),
                        size_bytes: entry_size(&legacy_path),
                        path: legacy_path,
                        origin: AssetOrigin::LegacyShared,
                    });
                }
            }
        }
        None
    }

    /// Lists merged assets across `data_dir/<subdir>` (takes precedence) and
    /// `legacy_data_dir/<subdir>` (zero-copy read-only fallback when distinct).
    pub fn list_shared_assets(&self, subdir: &str) -> Vec<ResolvedAsset> {
        let mut by_name: BTreeMap<String, ResolvedAsset> = BTreeMap::new();

        if let Some(legacy_root) = &self.legacy_data_dir {
            if legacy_root != &self.data_dir {
                scan_dir_into(
                    &legacy_root.join(subdir),
                    AssetOrigin::LegacyShared,
                    &mut by_name,
                );
            }
        }
        scan_dir_into(&self.data_dir.join(subdir), AssetOrigin::Next, &mut by_name);

        by_name.into_values().collect()
    }
}

fn scan_dir_into(dir: &Path, origin: AssetOrigin, out: &mut BTreeMap<String, ResolvedAsset>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name.ends_with(".partial") {
            continue;
        }
        let path = entry.path();
        let size_bytes = entry_size(&path);
        out.insert(
            name.clone(),
            ResolvedAsset {
                relative_name: name,
                path,
                origin,
                size_bytes,
            },
        );
    }
}

fn entry_size(path: &Path) -> u64 {
    if let Ok(meta) = std::fs::metadata(path) {
        if meta.is_file() {
            return meta.len();
        }
        if meta.is_dir() {
            return std::fs::read_dir(path)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.metadata().map(|m| m.len()).unwrap_or(0))
                .sum();
        }
    }
    0
}

fn default_app_support_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join("Library/Application Support");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata);
        }
    }
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        return PathBuf::from(xdg);
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".local/share");
    }
    std::env::temp_dir()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn shared_asset_resolver_prefers_next_and_falls_back_to_legacy_zero_copy() {
        let root = tempdir().unwrap();
        let next = root.path().join("next");
        let legacy = root.path().join("legacy");
        std::fs::create_dir_all(next.join("models")).unwrap();
        std::fs::create_dir_all(legacy.join("models")).unwrap();

        std::fs::write(legacy.join("models/shared.gguf"), b"legacy-weights").unwrap();
        std::fs::write(legacy.join("models/override.gguf"), b"old").unwrap();
        std::fs::write(next.join("models/override.gguf"), b"new-weights").unwrap();

        let paths = AppPaths::new(next.clone(), Some(legacy.clone()));

        let shared = paths.resolve_shared_asset("models", "shared.gguf").unwrap();
        assert_eq!(shared.origin, AssetOrigin::LegacyShared);
        assert_eq!(shared.path, legacy.join("models/shared.gguf"));
        assert!(!next.join("models/shared.gguf").exists());

        let overridden = paths
            .resolve_shared_asset("models", "override.gguf")
            .unwrap();
        assert_eq!(overridden.origin, AssetOrigin::Next);
        assert_eq!(overridden.size_bytes, 11);

        let listed = paths.list_shared_assets("models");
        assert_eq!(listed.len(), 2);
    }
}
