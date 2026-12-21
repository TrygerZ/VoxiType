//! Per-app mode commands.

use tauri::State;

use crate::error::AppError;
use crate::storage::PerAppModeRepository;
use crate::AppStateInner;

#[tauri::command]
pub fn get_per_app_modes(
    state: State<'_, AppStateInner>,
) -> std::result::Result<Vec<crate::storage::PerAppMode>, AppError> {
    PerAppModeRepository::new(&state.db).get_all()
}

pub(crate) fn validate_per_app_mode(
    mapping: &crate::storage::PerAppMode,
) -> std::result::Result<(), AppError> {
    super::check_non_empty("per-app process name", &mapping.app_process_name)?;
    super::check_len(
        "per-app process name",
        &mapping.app_process_name,
        super::MAX_IDENTIFIER_LEN,
    )?;
    if let Some(name) = mapping.app_display_name.as_deref() {
        super::check_len("per-app display name", name, super::MAX_IDENTIFIER_LEN)?;
    }
    super::settings::validate_mode_id("per-app mode id", &mapping.mode_id)
}

#[tauri::command]
pub fn set_per_app_mode(
    state: State<'_, AppStateInner>,
    mapping: crate::storage::PerAppMode,
) -> std::result::Result<(), AppError> {
    validate_per_app_mode(&mapping)?;
    super::settings::validate_custom_mode_ref(&state.db, "per-app mode id", &mapping.mode_id)?;
    PerAppModeRepository::new(&state.db).upsert(&mapping)
}

#[tauri::command]
pub fn delete_per_app_mode(
    state: State<'_, AppStateInner>,
    id: i64,
) -> std::result::Result<(), AppError> {
    PerAppModeRepository::new(&state.db).delete(id)
}

#[tauri::command]
pub fn get_active_app() -> Option<String> {
    crate::active_window::foreground_process_name()
}

#[tauri::command]
pub fn list_running_apps() -> Vec<String> {
    crate::active_window::list_visible_app_processes()
}
