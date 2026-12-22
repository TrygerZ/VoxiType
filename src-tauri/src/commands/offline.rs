//! IPC commands and startup helpers for the 1-click offline model & runtime manager.

use std::path::{Component, Path, PathBuf};

use tauri::{AppHandle, Runtime, State};

use crate::commands::misc::canonical_to_clean_string;
use crate::error::{AppError, Result};
use crate::events::emit_offline_download_progress;
use crate::offline::{
    current_platform_tag, download_model, download_runtime, find_installed_runtime_binary,
    find_model, find_runtime, model_file_path, part_file_path, runtime_dir, seal_runtime_binary,
    OfflineCatalogStatus, OfflineModelInfo, OfflineRuntimeInfo, OFFLINE_MODELS, OFFLINE_RUNTIMES,
};
use crate::storage::{Database, SettingsManager};
use crate::util::MutexExt;
use crate::AppStateInner;

pub(crate) const WHISPER_CPP_MODE_KEY: &str = "whisper_cpp_mode";
pub(crate) const MODE_MANAGED_SERVER: &str = "managed_server";
pub(crate) const MODE_BYO_CLI: &str = "byo_cli";
pub(crate) const WHISPER_SERVER_IDLE_UNLOAD_KEY: &str = "whisper_server_idle_unload_minutes";
pub(crate) const WHISPER_SERVER_RUNTIME_ID_KEY: &str = "whisper_server_runtime_id";
pub(crate) const WHISPER_SERVER_BINARY_PATH_KEY: &str = "whisper_server_binary_path";
pub(crate) const WHISPER_SERVER_BINARY_TOKEN_KEY: &str = "whisper_server_binary_token";
pub(crate) const WHISPER_SERVER_MODEL_ID_KEY: &str = "whisper_server_model_id";
pub(crate) const WHISPER_SERVER_MODEL_PATH_KEY: &str = "whisper_server_model_path";

const KIND_RUNTIME: &str = "runtime";
const KIND_MODEL: &str = "model";
const VERBATIM_PREFIX: &str = r"\\?\";
const OFFLINE_DIR_NAME: &str = "offline";

fn part_file_bytes(app_data_dir: &Path, kind: &str, id: &str) -> u64 {
    std::fs::metadata(part_file_path(app_data_dir, kind, id))
        .ok()
        .filter(|m| m.is_file())
        .map_or(0, |m| m.len())
}

fn clear_stt_cache(state: &AppStateInner) {
    *state.stt_engine.lock_recover() = None;
}

fn encode_json_string(value: &str) -> Result<String> {
    serde_json::to_string(value).map_err(AppError::from)
}

fn persist_string_batch(settings: &SettingsManager<'_>, pairs: &[(&str, &str)]) -> Result<()> {
    let mut encoded = Vec::with_capacity(pairs.len());
    for (key, value) in pairs {
        encoded.push((*key, encode_json_string(value)?));
    }
    let refs: Vec<(&str, &str)> = encoded.iter().map(|(k, v)| (*k, v.as_str())).collect();
    settings.set_raw_batch(&refs)
}

fn clean_canonical_str(path: &Path, context: &str) -> Result<String> {
    let canonical = path
        .canonicalize()
        .map_err(|e| AppError::internal(format!("Failed to canonicalize {context}: {e}")))?;
    Ok(canonical_to_clean_string(&canonical))
}

fn remove_file_ignoring_missing(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(AppError::internal(format!(
            "Failed to remove '{}': {e}",
            path.display()
        ))),
    }
}

fn remove_dir_ignoring_missing(path: &Path) -> Result<()> {
    match std::fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(AppError::internal(format!(
            "Failed to remove directory '{}': {e}",
            path.display()
        ))),
    }
}

fn active_runtime_installed(state: &AppStateInner, settings: &SettingsManager<'_>) -> bool {
    let Some(id) = settings
        .get::<String>(WHISPER_SERVER_RUNTIME_ID_KEY)
        .ok()
        .flatten()
    else {
        return false;
    };
    let Some(manifest) = find_runtime(&id) else {
        return false;
    };
    find_installed_runtime_binary(
        &runtime_dir(&state.app_data_dir, manifest.id),
        manifest.binary_name,
    )
    .is_some()
}

fn active_model_installed(state: &AppStateInner, settings: &SettingsManager<'_>) -> bool {
    let Some(id) = settings
        .get::<String>(WHISPER_SERVER_MODEL_ID_KEY)
        .ok()
        .flatten()
    else {
        return false;
    };
    let Some(manifest) = find_model(&id) else {
        return false;
    };
    model_file_path(&state.app_data_dir, manifest.filename).is_file()
}

fn persist_active_runtime(
    state: &AppStateInner,
    runtime_id: &str,
    clean_binary_path: &str,
    token: &str,
) -> Result<()> {
    let settings = SettingsManager::new(&state.db);
    persist_string_batch(
        &settings,
        &[
            (WHISPER_SERVER_RUNTIME_ID_KEY, runtime_id),
            (WHISPER_SERVER_BINARY_PATH_KEY, clean_binary_path),
            (WHISPER_SERVER_BINARY_TOKEN_KEY, token),
            (WHISPER_CPP_MODE_KEY, MODE_MANAGED_SERVER),
        ],
    )?;
    state.whisper_server.stop();
    clear_stt_cache(state);
    Ok(())
}

fn persist_active_model(
    state: &AppStateInner,
    model_id: &str,
    clean_model_path: &str,
    enable_managed_mode: bool,
) -> Result<()> {
    let settings = SettingsManager::new(&state.db);
    let mut entries = vec![
        (WHISPER_SERVER_MODEL_ID_KEY, model_id),
        (WHISPER_SERVER_MODEL_PATH_KEY, clean_model_path),
    ];
    if enable_managed_mode {
        entries.push((WHISPER_CPP_MODE_KEY, MODE_MANAGED_SERVER));
    }
    persist_string_batch(&settings, &entries)?;
    state.whisper_server.stop();
    clear_stt_cache(state);
    Ok(())
}

fn strip_verbatim(raw: &str) -> &str {
    raw.strip_prefix(VERBATIM_PREFIX).unwrap_or(raw)
}

fn is_safe_relative_subpath(rel: &Path) -> bool {
    !rel.as_os_str().is_empty()
        && rel
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

fn relative_under_offline(stored_path: &str, source_dir: &Path) -> Option<PathBuf> {
    let clean_stored = strip_verbatim(stored_path);
    let stored = Path::new(clean_stored);
    let raw_offline = source_dir.join(OFFLINE_DIR_NAME);
    let raw_clean = strip_verbatim(&raw_offline.to_string_lossy()).to_string();
    let candidates = [
        Some(PathBuf::from(raw_clean)),
        raw_offline
            .canonicalize()
            .ok()
            .map(|p| PathBuf::from(canonical_to_clean_string(&p))),
    ];
    for base in candidates.into_iter().flatten() {
        if let Ok(rel) = stored.strip_prefix(&base) {
            if is_safe_relative_subpath(rel) {
                return Some(rel.to_path_buf());
            }
        }
    }
    None
}

fn reanchor_runtime_binary(
    settings: &SettingsManager<'_>,
    master_key: &[u8; 32],
    source_dir: &Path,
    target_dir: &Path,
) -> Result<()> {
    let binary_path = settings
        .get::<String>(WHISPER_SERVER_BINARY_PATH_KEY)?
        .unwrap_or_default();
    if binary_path.trim().is_empty() {
        return Ok(());
    }
    let token = settings
        .get::<String>(WHISPER_SERVER_BINARY_TOKEN_KEY)?
        .unwrap_or_default();
    if token.trim().is_empty() {
        tracing::warn!("Skipping runtime binary re-anchor: sealed token is missing");
        return Ok(());
    }
    let sealed_path = match crate::crypto::open_token(&token, master_key) {
        Ok(path) => path,
        Err(_) => {
            tracing::warn!("Skipping runtime binary re-anchor: sealed token verification failed");
            return Ok(());
        }
    };
    if strip_verbatim(&sealed_path) != strip_verbatim(&binary_path) {
        tracing::warn!(
            "Skipping runtime binary re-anchor: sealed token does not match stored path"
        );
        return Ok(());
    }
    let Some(rel) = relative_under_offline(&binary_path, source_dir) else {
        return Ok(());
    };
    let new_bin = target_dir.join(OFFLINE_DIR_NAME).join(rel);
    if !new_bin.is_file() {
        tracing::warn!(
            "Skipping runtime binary re-anchor: migrated binary missing at '{}'",
            new_bin.display()
        );
        return Ok(());
    }
    let (new_clean_bin, new_token) = seal_runtime_binary(&new_bin, master_key)?;
    persist_string_batch(
        settings,
        &[
            (WHISPER_SERVER_BINARY_PATH_KEY, &new_clean_bin),
            (WHISPER_SERVER_BINARY_TOKEN_KEY, &new_token),
        ],
    )
}

fn reanchor_model_path(
    settings: &SettingsManager<'_>,
    source_dir: &Path,
    target_dir: &Path,
) -> Result<()> {
    let model_path = settings
        .get::<String>(WHISPER_SERVER_MODEL_PATH_KEY)?
        .unwrap_or_default();
    if model_path.trim().is_empty() {
        return Ok(());
    }
    let Some(rel) = relative_under_offline(&model_path, source_dir) else {
        return Ok(());
    };
    let new_model = target_dir.join(OFFLINE_DIR_NAME).join(rel);
    if !new_model.is_file() {
        tracing::warn!(
            "Skipping model path re-anchor: migrated model missing at '{}'",
            new_model.display()
        );
        return Ok(());
    }
    let new_clean_model = clean_canonical_str(&new_model, "migrated offline model")?;
    settings.set(WHISPER_SERVER_MODEL_PATH_KEY, &new_clean_model)
}

pub fn get_offline_catalog_inner(state: &AppStateInner) -> Result<OfflineCatalogStatus> {
    let settings = SettingsManager::new(&state.db);
    let mode = settings
        .get::<String>(WHISPER_CPP_MODE_KEY)?
        .unwrap_or_else(|| MODE_BYO_CLI.to_string());
    let stored_runtime_id = settings.get::<String>(WHISPER_SERVER_RUNTIME_ID_KEY)?;
    let stored_model_id = settings.get::<String>(WHISPER_SERVER_MODEL_ID_KEY)?;
    let server_status = state.whisper_server.status();
    let platform = current_platform_tag();

    let runtimes: Vec<OfflineRuntimeInfo> = OFFLINE_RUNTIMES
        .iter()
        .map(|rt| {
            let installed = find_installed_runtime_binary(
                &runtime_dir(&state.app_data_dir, rt.id),
                rt.binary_name,
            )
            .is_some();
            OfflineRuntimeInfo {
                id: rt.id.to_string(),
                name: rt.name.to_string(),
                platform: rt.platform.to_string(),
                accelerator: rt.accelerator,
                version: rt.version.to_string(),
                size_bytes: rt.size_bytes,
                installed,
                partial_bytes: part_file_bytes(&state.app_data_dir, KIND_RUNTIME, rt.id),
                active: stored_runtime_id.as_deref() == Some(rt.id) && installed,
                available_for_platform: rt.platform == platform,
            }
        })
        .collect();

    let models: Vec<OfflineModelInfo> = OFFLINE_MODELS
        .iter()
        .map(|m| {
            let installed = model_file_path(&state.app_data_dir, m.filename).is_file();
            OfflineModelInfo {
                id: m.id.to_string(),
                name: m.name.to_string(),
                filename: m.filename.to_string(),
                size_bytes: m.size_bytes,
                ram_mb: m.ram_mb,
                quantization: m.quantization.to_string(),
                recommended: m.recommended,
                installed,
                partial_bytes: part_file_bytes(&state.app_data_dir, KIND_MODEL, m.id),
                active: stored_model_id.as_deref() == Some(m.id) && installed,
            }
        })
        .collect();

    let active_runtime_id = runtimes.iter().find(|r| r.active).map(|r| r.id.clone());
    let active_model_id = models.iter().find(|m| m.active).map(|m| m.id.clone());

    Ok(OfflineCatalogStatus {
        mode,
        server_running: server_status.running,
        server_port: server_status.port,
        active_runtime_id,
        active_model_id,
        runtimes,
        models,
    })
}

pub fn delete_offline_item_inner(state: &AppStateInner, kind: &str, id: &str) -> Result<()> {
    if state.offline_downloads.is_active() {
        return Err(AppError::work_in_progress(
            "Cannot delete offline assets while a download is in progress",
        ));
    }
    let settings = SettingsManager::new(&state.db);
    match kind {
        KIND_RUNTIME => {
            let manifest = find_runtime(id).ok_or_else(|| {
                AppError::invalid_input(format!("Unknown offline runtime '{id}'"))
            })?;
            remove_file_ignoring_missing(&part_file_path(&state.app_data_dir, KIND_RUNTIME, id))?;
            let is_active = settings
                .get::<String>(WHISPER_SERVER_RUNTIME_ID_KEY)?
                .as_deref()
                == Some(manifest.id);
            if is_active {
                state.whisper_server.stop();
                persist_string_batch(
                    &settings,
                    &[
                        (WHISPER_SERVER_RUNTIME_ID_KEY, ""),
                        (WHISPER_SERVER_BINARY_PATH_KEY, ""),
                        (WHISPER_SERVER_BINARY_TOKEN_KEY, ""),
                    ],
                )?;
                clear_stt_cache(state);
            }
            remove_dir_ignoring_missing(&runtime_dir(&state.app_data_dir, manifest.id))
        }
        KIND_MODEL => {
            let manifest = find_model(id)
                .ok_or_else(|| AppError::invalid_input(format!("Unknown offline model '{id}'")))?;
            remove_file_ignoring_missing(&part_file_path(&state.app_data_dir, KIND_MODEL, id))?;
            let is_active = settings
                .get::<String>(WHISPER_SERVER_MODEL_ID_KEY)?
                .as_deref()
                == Some(manifest.id);
            if is_active {
                state.whisper_server.stop();
                persist_string_batch(
                    &settings,
                    &[
                        (WHISPER_SERVER_MODEL_ID_KEY, ""),
                        (WHISPER_SERVER_MODEL_PATH_KEY, ""),
                    ],
                )?;
                clear_stt_cache(state);
            }
            remove_file_ignoring_missing(&model_file_path(&state.app_data_dir, manifest.filename))
        }
        other => Err(AppError::invalid_input(format!(
            "Unknown offline item kind '{other}'"
        ))),
    }
}

pub fn activate_offline_item_inner(state: &AppStateInner, kind: &str, id: &str) -> Result<()> {
    match kind {
        KIND_RUNTIME => {
            let manifest = find_runtime(id).ok_or_else(|| {
                AppError::invalid_input(format!("Unknown offline runtime '{id}'"))
            })?;
            if manifest.platform != current_platform_tag() {
                return Err(AppError::invalid_input(format!(
                    "Offline runtime '{id}' is not available for platform '{}'",
                    current_platform_tag()
                )));
            }
            let bin = find_installed_runtime_binary(
                &runtime_dir(&state.app_data_dir, manifest.id),
                manifest.binary_name,
            )
            .ok_or_else(|| {
                AppError::offline_runtime(format!("Offline runtime '{id}' is not installed"))
            })?;
            let (clean_bin, token) = seal_runtime_binary(&bin, &state.master_key)?;
            persist_active_runtime(state, manifest.id, &clean_bin, &token)
        }
        KIND_MODEL => {
            let manifest = find_model(id)
                .ok_or_else(|| AppError::invalid_input(format!("Unknown offline model '{id}'")))?;
            let model_path = model_file_path(&state.app_data_dir, manifest.filename);
            if !model_path.is_file() {
                return Err(AppError::model_not_found(format!(
                    "Offline model '{id}' is not installed"
                )));
            }
            let clean_model = clean_canonical_str(&model_path, "offline model")?;
            let has_runtime = active_runtime_installed(state, &SettingsManager::new(&state.db));
            persist_active_model(state, manifest.id, &clean_model, has_runtime)
        }
        other => Err(AppError::invalid_input(format!(
            "Unknown offline item kind '{other}'"
        ))),
    }
}

pub fn reanchor_migrated_offline_paths(
    db: &Database,
    master_key: &[u8; 32],
    source_dir: &Path,
    target_dir: &Path,
) -> Result<()> {
    if source_dir == target_dir {
        return Ok(());
    }
    let settings = SettingsManager::new(db);
    reanchor_runtime_binary(&settings, master_key, source_dir, target_dir)?;
    reanchor_model_path(&settings, source_dir, target_dir)
}

#[tauri::command]
pub fn get_offline_catalog(state: State<'_, AppStateInner>) -> Result<OfflineCatalogStatus> {
    get_offline_catalog_inner(&state)
}

#[tauri::command]
pub async fn download_offline_item<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppStateInner>,
    kind: String,
    id: String,
) -> Result<()> {
    match kind.as_str() {
        KIND_RUNTIME => {
            let manifest = find_runtime(&id).ok_or_else(|| {
                AppError::invalid_input(format!("Unknown offline runtime '{id}'"))
            })?;
            if manifest.platform != current_platform_tag() {
                return Err(AppError::invalid_input(format!(
                    "Offline runtime '{id}' is not available for platform '{}'",
                    current_platform_tag()
                )));
            }
            let installed = download_runtime(
                &state.app_data_dir,
                manifest,
                &state.master_key,
                &state.offline_downloads,
                |progress| emit_offline_download_progress(&app, progress),
            )
            .await?;
            let settings = SettingsManager::new(&state.db);
            let current_active = settings.get::<String>(WHISPER_SERVER_RUNTIME_ID_KEY)?;
            let should_activate = !active_runtime_installed(&state, &settings)
                || current_active.as_deref() == Some(manifest.id);
            if should_activate {
                let clean_bin = canonical_to_clean_string(&installed.binary_path);
                persist_active_runtime(&state, manifest.id, &clean_bin, &installed.binary_token)?;
            }
            Ok(())
        }
        KIND_MODEL => {
            let manifest = find_model(&id)
                .ok_or_else(|| AppError::invalid_input(format!("Unknown offline model '{id}'")))?;
            let dest_path = download_model(
                &state.app_data_dir,
                manifest,
                &state.offline_downloads,
                |progress| emit_offline_download_progress(&app, progress),
            )
            .await?;
            let settings = SettingsManager::new(&state.db);
            let current_active = settings.get::<String>(WHISPER_SERVER_MODEL_ID_KEY)?;
            let should_activate = !active_model_installed(&state, &settings)
                || current_active.as_deref() == Some(manifest.id);
            if should_activate {
                let clean_model = clean_canonical_str(&dest_path, "downloaded offline model")?;
                let has_runtime = active_runtime_installed(&state, &settings);
                persist_active_model(&state, manifest.id, &clean_model, has_runtime)?;
            }
            Ok(())
        }
        other => Err(AppError::invalid_input(format!(
            "Unknown offline item kind '{other}'"
        ))),
    }
}

#[tauri::command]
pub fn cancel_offline_download(state: State<'_, AppStateInner>) {
    state.offline_downloads.request_cancel();
}

#[tauri::command]
pub fn delete_offline_item(
    state: State<'_, AppStateInner>,
    kind: String,
    id: String,
) -> Result<()> {
    delete_offline_item_inner(&state, &kind, &id)
}

#[tauri::command]
pub fn activate_offline_item(
    state: State<'_, AppStateInner>,
    kind: String,
    id: String,
) -> Result<()> {
    activate_offline_item_inner(&state, &kind, &id)
}

#[tauri::command]
pub fn stop_whisper_server(state: State<'_, AppStateInner>) {
    state.whisper_server.stop();
}
