//! Hotword Tauri Commands

use crate::managers::HotwordManager;
use crate::settings::{Hotword, HotwordCategoryMeta, HotwordScenario};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};

use crate::managers::history::HistoryManager;

#[tauri::command]
pub fn get_hotwords(app: AppHandle) -> Result<Vec<Hotword>, String> {
    let hm = app.state::<Arc<HistoryManager>>();
    let manager = HotwordManager::new(hm.db_path.clone());
    manager.get_all().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn add_hotword(
    app: AppHandle,
    target: String,
    originals: Vec<String>,
    force_replace_originals: Vec<String>,
    category: Option<String>,
    scenarios: Vec<HotwordScenario>,
) -> Result<Hotword, String> {
    let hm = app.state::<Arc<HistoryManager>>();
    let manager = HotwordManager::new(hm.db_path.clone());
    let scenarios_opt = if scenarios.is_empty() {
        None
    } else {
        Some(scenarios)
    };
    manager
        .add(
            target,
            originals,
            force_replace_originals,
            category,
            scenarios_opt,
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn update_hotword(
    app: AppHandle,
    id: i64,
    target: Option<String>,
    originals: Vec<String>,
    force_replace_originals: Vec<String>,
    category: String,
    scenarios: Vec<HotwordScenario>,
) -> Result<(), String> {
    let hm = app.state::<Arc<HistoryManager>>();
    let manager = HotwordManager::new(hm.db_path.clone());
    manager
        .update(
            id,
            target,
            originals,
            force_replace_originals,
            category,
            scenarios,
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_hotword(app: AppHandle, id: i64) -> Result<(), String> {
    let hm = app.state::<Arc<HistoryManager>>();
    let manager = HotwordManager::new(hm.db_path.clone());
    manager.delete(id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn infer_hotword_category(target: String) -> String {
    HotwordManager::infer_category(&target)
}

#[tauri::command]
pub fn adjust_hotword_use_count(app: AppHandle, id: i64, delta: i64) -> Result<i64, String> {
    let hm = app.state::<Arc<HistoryManager>>();
    let manager = HotwordManager::new(hm.db_path.clone());
    manager
        .adjust_use_count(id, delta)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn increment_hotword_false_positive(app: AppHandle, id: i64) -> Result<(), String> {
    let hm = app.state::<Arc<HistoryManager>>();
    let manager = HotwordManager::new(hm.db_path.clone());
    manager
        .increment_false_positive(id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_hotword_suggestions(app: AppHandle) -> Result<Vec<Hotword>, String> {
    let hm = app.state::<Arc<HistoryManager>>();
    let manager = HotwordManager::new(hm.db_path.clone());
    manager.get_suggestions().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn accept_hotword_suggestion(app: AppHandle, id: i64) -> Result<(), String> {
    let hm = app.state::<Arc<HistoryManager>>();
    let manager = HotwordManager::new(hm.db_path.clone());
    manager.accept_suggestion(id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn dismiss_hotword_suggestion(app: AppHandle, id: i64) -> Result<(), String> {
    let hm = app.state::<Arc<HistoryManager>>();
    let manager = HotwordManager::new(hm.db_path.clone());
    manager.dismiss_suggestion(id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn accept_all_hotword_suggestions(app: AppHandle) -> Result<u64, String> {
    let hm = app.state::<Arc<HistoryManager>>();
    let manager = HotwordManager::new(hm.db_path.clone());
    manager.accept_all_suggestions().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn dismiss_all_hotword_suggestions(app: AppHandle) -> Result<u64, String> {
    let hm = app.state::<Arc<HistoryManager>>();
    let manager = HotwordManager::new(hm.db_path.clone());
    manager.dismiss_all_suggestions().map_err(|e| e.to_string())
}

// ── Category CRUD Commands ──────────────────────────────────────────────

#[tauri::command]
pub fn get_hotword_categories(app: AppHandle) -> Result<Vec<HotwordCategoryMeta>, String> {
    let hm = app.state::<Arc<HistoryManager>>();
    let manager = HotwordManager::new(hm.db_path.clone());
    manager.get_categories().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn add_hotword_category(
    app: AppHandle,
    id: String,
    label: String,
    color: String,
    icon: String,
) -> Result<HotwordCategoryMeta, String> {
    let hm = app.state::<Arc<HistoryManager>>();
    let manager = HotwordManager::new(hm.db_path.clone());
    manager
        .add_category(&id, &label, &color, &icon)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn update_hotword_category(
    app: AppHandle,
    id: String,
    label: Option<String>,
    color: Option<String>,
    icon: Option<String>,
    sort_order: Option<i64>,
) -> Result<(), String> {
    let hm = app.state::<Arc<HistoryManager>>();
    let manager = HotwordManager::new(hm.db_path.clone());
    manager
        .update_category(
            &id,
            label.as_deref(),
            color.as_deref(),
            icon.as_deref(),
            sort_order,
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_hotword_category(app: AppHandle, id: String) -> Result<(), String> {
    let hm = app.state::<Arc<HistoryManager>>();
    let manager = HotwordManager::new(hm.db_path.clone());
    manager.delete_category(&id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn undo_post_insert_hotword(app: AppHandle, token: String) -> Result<bool, String> {
    let undone = crate::post_insert_learn::undo_post_insert_hotword(&token)?;
    crate::overlay::dismiss_overlay_notice(&app);
    if undone {
        let _ = app.emit("hotwords-updated", ());
    }
    Ok(undone)
}
