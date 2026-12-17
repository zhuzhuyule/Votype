//! Standalone read-only legacy import & idempotency verifier.
//! Runs two consecutive imports from `com.votype.app` into a fresh isolated temp directory
//! and prints strictly sanitized counts & zero-copy model discovery telemetry (NEVER prints keys).

use std::path::PathBuf;
use votype_core::db::Database;
use votype_core::legacy_import::import_from_legacy;
use votype_core::paths::AppPaths;
use votype_core::registry::ModelRegistry;
use votype_core::settings::AppSettings;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let legacy_dir = args.get(1).map(PathBuf::from).unwrap_or_else(|| {
        AppPaths::system_default()
            .legacy_data_dir
            .expect("legacy dir missing")
    });

    let isolated = tempfile::tempdir()?;
    let target_dir = isolated.path().join("com.votype.app");
    let paths = AppPaths::new(target_dir, Some(legacy_dir));
    paths.ensure_next_dirs()?;

    let db = Database::open(&paths.db_path())?;
    let mut settings = AppSettings::default();

    let run1 = import_from_legacy(&paths, &db, &mut settings)?;
    let run2 = import_from_legacy(&paths, &db, &mut settings)?;

    // Verify strict idempotency
    assert_eq!(
        run2.history_inserted, 0,
        "second import must insert 0 duplicate history rows"
    );
    assert_eq!(
        run2.hotwords_inserted, 0,
        "second import must insert 0 duplicate hotwords"
    );
    assert_eq!(
        run2.corrections_inserted, 0,
        "second import must insert 0 duplicate corrections"
    );
    assert_eq!(
        run2.daily_vocab_inserted, 0,
        "second import must insert 0 duplicate daily vocab"
    );
    assert_eq!(run1.history_total_after, run2.history_total_after);
    assert_eq!(run1.hotwords_total_after, run2.hotwords_total_after);

    // Verify zero-copy: target models/ dir must remain completely empty while registry discovers shared legacy models
    let copied_models = std::fs::read_dir(paths.models_dir())?.count();
    assert_eq!(
        copied_models, 0,
        "zero-copy violation: files were copied into next models/"
    );

    let reg = ModelRegistry::builtin();
    let resolved = reg.resolve_all(&paths);
    let shared_discovered: Vec<&str> = resolved
        .iter()
        .filter(|m| m.installed && m.shared_from_legacy)
        .map(|m| m.descriptor.id.as_str())
        .collect();

    // Ensure settings JSON debug/UI output never leaks any configured key
    let ui_json = serde_json::to_string(&settings.redacted_for_ui())?;
    for entries in settings.api_keys.0.values() {
        for e in entries {
            if e.key.len() >= 8 {
                assert!(
                    !ui_json.contains(&e.key),
                    "secret leaked into redacted UI settings"
                );
            }
        }
    }

    println!(
        "{}",
        serde_json::json!({
            "ok": true,
            "idempotent": true,
            "zeroCopyVerified": copied_models == 0,
            "configuredKeyProvidersCount": settings.api_keys.0.len(),
            "run1": run1,
            "run2": run2,
            "sharedModelsDiscovered": shared_discovered
        })
    );
    Ok(())
}
