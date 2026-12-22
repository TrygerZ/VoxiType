//! VoxiType — free & open-source voice-to-text.
//!
//! Library root. Wires modules into the Tauri application and exposes the
//! managed [`AppStateInner`] shared by all commands.

pub mod active_window;
pub mod audio;
pub mod commands;
pub mod crypto;
pub mod data_dir;
mod data_dir_acl;
pub mod error;
pub mod events;
pub mod export;
pub mod hotkey;
pub mod injection;
pub mod llm;
pub mod logging;
pub mod offline;
pub mod overlay;
pub mod pipeline;
pub mod sound;
pub mod storage;
pub mod stt;
pub mod tray;
pub mod updater;
pub mod util;

#[cfg(test)]
mod v0100_u31_tests;
#[cfg(test)]
mod v0100_u32_tests;
#[cfg(test)]
mod v0100_u33_tests;
#[cfg(test)]
mod v0100_u34_tests;
#[cfg(test)]
mod v0100_u35_tests;
#[cfg(test)]
mod v0110_u41_tests;
#[cfg(test)]
mod v0110_u42_tests;
#[cfg(test)]
mod v0110_u43_tests;
#[cfg(test)]
mod v0110_u44_tests;
#[cfg(test)]
mod v090_u21_tests;
#[cfg(test)]
mod v090_u22_tests;
#[cfg(test)]
mod v090_u23_tests;
#[cfg(test)]
mod v090_u24_tests;
#[cfg(test)]
mod v090_u25_tests;

use std::collections::HashMap;
use std::path::PathBuf;

use tauri::{Manager, Runtime};

use hotkey::HotkeyConfig;
use pipeline::PipelineOrchestrator;
use storage::{Database, HistoryRepository, SettingsManager};

/// Cached STT engine: (engine kind, cache key, engine instance).
type SttEngineCache = Option<(
    crate::stt::SttEngineKind,
    String,
    std::sync::Arc<dyn crate::stt::SttEngine>,
)>;

/// Shared application state stored in Tauri's managed state.
pub struct AppStateInner {
    pub db: Database,
    pub pipeline: PipelineOrchestrator,
    pub app_data_dir: PathBuf,
    pub default_app_data_dir: PathBuf,
    pub master_key: [u8; 32],
    /// Keeps the file-log writer thread alive; flushed on drop.
    pub _log_guard: Option<tracing_appender::non_blocking::WorkerGuard>,
    pub stt_engine: std::sync::Mutex<SttEngineCache>,
    /// Canonical paths from the most recent native picker result, per picker
    /// kind (e.g. "whisper_binary"). Paths written back over IPC must match
    /// one of these exactly, so a compromised webview cannot invent
    /// attacker-controlled paths.
    pub last_picker_dirs: std::sync::Mutex<HashMap<String, Vec<PathBuf>>>,
    /// Canonical paths authorized by the most recent native OS drop event.
    pub authorized_drop_paths: std::sync::Mutex<Vec<PathBuf>>,
    pub widget_timer: overlay::WidgetTimerState,
    /// Onboarding microphone level meter, independent of the dictation pipeline.
    pub mic_meter: crate::audio::MicMeterState,
    /// App-managed warm loopback `whisper-server` runtime supervisor.
    pub whisper_server: std::sync::Arc<crate::stt::WhisperServerManager>,
    /// Single active download guard and cancellation flag for offline assets.
    pub offline_downloads: crate::offline::OfflineDownloadState,
}

impl AppStateInner {
    fn new(app_data_dir: PathBuf, default_app_data_dir: PathBuf) -> error::Result<Self> {
        data_dir::validate_data_dir(&app_data_dir)?;
        let db_path = app_data_dir.join("data").join("voxitype.db");
        tracing::info!("Opening database at '{}'", db_path.display());
        let db = Database::open(&db_path)?;
        let master_key = crypto::get_master_key(&app_data_dir, &default_app_data_dir)?;

        // Prune old history based on retention days setting
        let settings = SettingsManager::new(&db);
        let retention_days = settings
            .get::<u32>("history_retention_days")
            .ok()
            .flatten()
            .unwrap_or(90);
        let history_repo = HistoryRepository::new(&db);
        if let Err(e) = history_repo.prune_old_history(retention_days) {
            tracing::warn!("Failed to prune old history: {e}");
        }

        migrate_legacy_api_key(&db, &master_key)?;
        migrate_legacy_llm_settings(&db)?;
        clear_seeded_whisper_binary_placeholder(&db)?;

        Ok(Self {
            db,
            pipeline: PipelineOrchestrator::new(),
            app_data_dir,
            default_app_data_dir,
            master_key,
            _log_guard: None,
            stt_engine: std::sync::Mutex::new(None),
            last_picker_dirs: std::sync::Mutex::new(HashMap::new()),
            authorized_drop_paths: std::sync::Mutex::new(Vec::new()),
            widget_timer: overlay::WidgetTimerState::new(),
            mic_meter: crate::audio::MicMeterState::new(),
            whisper_server: std::sync::Arc::new(crate::stt::WhisperServerManager::new()),
            offline_downloads: crate::offline::OfflineDownloadState::new(),
        })
    }
}

const MAIN_WINDOW_LABEL: &str = "main";
const FLOATING_WIDGET_LABEL: &str = "floating-widget";

/// Upgrade-on-startup: re-encrypt any legacy plaintext API keys in place.
///
/// Idempotent - no-ops when a key is absent, empty, or already carries the
/// `enc:v1:` prefix. Fails closed with an explicit error if re-encryption or
/// persistence fails so unencrypted keys are never retained at rest.
fn migrate_legacy_api_key(db: &Database, master_key: &[u8; 32]) -> error::Result<()> {
    let settings = SettingsManager::new(db);
    for &key_name in commands::ENCRYPTED_SETTING_KEYS {
        let Some(stored) = settings.get::<String>(key_name)? else {
            continue;
        };
        if let Some(encrypted) = crypto::migrate_plaintext_key(&stored, master_key)? {
            settings.set(key_name, &encrypted)?;
            tracing::info!("Migrated legacy plaintext {key_name} to encrypted storage");
        }
    }
    Ok(())
}

const LEGACY_OLLAMA_MODEL: &str = "qwen2.5:3b";
const DEFAULT_GROQ_LLM_MODEL: &str = "llama-3.1-8b-instant";

fn migrate_legacy_ollama(settings: &SettingsManager<'_>) -> error::Result<()> {
    let existing = settings
        .get::<String>("llm_model")?
        .unwrap_or_default()
        .trim()
        .to_string();
    let model = if existing.is_empty() {
        LEGACY_OLLAMA_MODEL.to_string()
    } else {
        existing
    };
    let model_json = serde_json::to_string(&model)?;
    settings.set_raw_batch(&[
        ("llm_engine", "\"openai_compatible\""),
        ("llm_provider", "\"local_ollama\""),
        ("llm_base_url", "\"http://localhost:11434/v1\""),
        ("llm_model", model_json.as_str()),
    ])?;
    tracing::info!("Migrated legacy llm_engine=ollama to openai_compatible (local_ollama)");
    Ok(())
}

fn migrate_legacy_groq(settings: &SettingsManager<'_>) -> error::Result<()> {
    let existing = settings
        .get::<String>("llm_model")?
        .unwrap_or_default()
        .trim()
        .to_string();
    let model = if existing.is_empty() || existing == LEGACY_OLLAMA_MODEL {
        DEFAULT_GROQ_LLM_MODEL.to_string()
    } else {
        existing
    };
    let model_json = serde_json::to_string(&model)?;
    settings.set_raw_batch(&[
        ("llm_engine", "\"openai_compatible\""),
        ("llm_provider", "\"groq\""),
        ("llm_base_url", "\"https://api.groq.com/openai/v1\""),
        ("llm_reuse_stt_key", "true"),
        ("llm_model", model_json.as_str()),
    ])?;
    tracing::info!("Migrated legacy llm_engine=groq to openai_compatible (groq)");
    Ok(())
}

/// Upgrade-on-startup: migrate legacy `llm_engine = "ollama"` or `"groq"` rows
/// to the unified `openai_compatible` configuration idempotently.
pub(crate) fn migrate_legacy_llm_settings(db: &Database) -> error::Result<()> {
    let settings = SettingsManager::new(db);
    match settings.get::<String>("llm_engine")?.as_deref() {
        Some("ollama") => migrate_legacy_ollama(&settings),
        Some("groq") => migrate_legacy_groq(&settings),
        _ => Ok(()),
    }
}

/// Legacy seeded placeholder for the whisper.cpp binary path.
///
/// Installs seeded before the placeholder fix stored this literal, which the
/// settings UI then displayed as a chosen binary.
const LEGACY_WHISPER_BINARY_PLACEHOLDER: &str = "whisper-cli";

/// Clear the legacy seeded placeholder for the whisper.cpp binary path.
///
/// Installs seeded before the placeholder fix stored the literal
/// `whisper-cli`, which the settings UI then displayed as a chosen binary.
/// The literal can never be a valid picked path (the picker gate requires a
/// token sealed to a canonical path), so an exact match is always the seed.
/// Idempotent; leaves every other value untouched.
fn clear_seeded_whisper_binary_placeholder(db: &Database) -> error::Result<()> {
    const BINARY_PATH_SETTING: &str = "whisper_cpp_binary_path";
    let settings = SettingsManager::new(db);

    let stored = settings.get::<String>(BINARY_PATH_SETTING)?;
    if stored.as_deref() == Some(LEGACY_WHISPER_BINARY_PLACEHOLDER) {
        settings.set(BINARY_PATH_SETTING, &"")?;
        tracing::info!("Cleared legacy seeded {BINARY_PATH_SETTING} placeholder");
    }

    Ok(())
}

/// Replace the platform-agnostic hotkey seed with the platform default.
///
/// `schema.sql` seeds `Ctrl+Space` on every fresh database because SQL cannot
/// express a platform default. On macOS that accelerator is reserved for
/// input-source switching, so the untouched seed is replaced. The replacement
/// is persisted so the Settings UI shows the effective accelerator. A value
/// other than the exact seed is returned unchanged. The one ambiguous case (a
/// macOS user who deliberately re-picked `Ctrl+Space` with PTT mode) is
/// indistinguishable from the seed and gets replaced once; same trade-off as
/// the existing whisper placeholder cleanup, accepted for a one-time
/// migration.
fn normalize_seeded_hotkey(db: &Database) -> HotkeyConfig {
    const SEEDED_HOTKEY_KEY: &str = "Ctrl+Space";
    let is_seed =
        |cfg: &HotkeyConfig| cfg.key == SEEDED_HOTKEY_KEY && cfg.mode == hotkey::HotkeyMode::Ptt;
    let stored = SettingsManager::new(db)
        .get::<HotkeyConfig>("hotkey")
        .ok()
        .flatten();
    // Match on `stored.as_ref()` and clone: matching `stored` by value moves
    // it, and the `is_some_and` check below still needs the original.
    let cfg = match stored.as_ref() {
        Some(s) if is_seed(s) => HotkeyConfig::default(),
        Some(s) => s.clone(),
        None => HotkeyConfig::default(),
    };
    // Persist whenever the stored value differs from the effective one, which
    // covers both the seed and a deleted row; otherwise the Settings UI would
    // show a fallback that no longer matches the registered accelerator.
    let needs_persist = match stored.as_ref() {
        Some(s) => s.key != cfg.key || s.mode != cfg.mode,
        None => true,
    };
    if needs_persist {
        if let Err(e) = SettingsManager::new(db).set("hotkey", &cfg) {
            tracing::warn!("Failed to persist normalized hotkey: {e}");
        }
    }
    cfg
}

/// Initialize application state, falling back to `default_app_data_dir` if
/// opening a custom `app_data_dir` fails.
///
/// Returns `(state, fallback_occurred)`. The caller attaches `log_guard`
/// only after state construction succeeds, ensuring the logging worker
/// thread is not dropped if custom state initialization fails.
fn init_app_state(
    app_data_dir: PathBuf,
    default_app_data_dir: PathBuf,
) -> Result<(AppStateInner, bool), String> {
    match AppStateInner::new(app_data_dir.clone(), default_app_data_dir.clone()) {
        Ok(state) => Ok((state, false)),
        Err(error) if app_data_dir != default_app_data_dir => {
            let message =
                data_dir::fallback_error_message(&app_data_dir, &default_app_data_dir, &error);
            tracing::error!("{message}");
            data_dir::record_error(&default_app_data_dir, &message);
            let _ = std::fs::remove_file(default_app_data_dir.join(data_dir::DATA_DIR_MARKER_FILE));
            let state = AppStateInner::new(default_app_data_dir.clone(), default_app_data_dir)
                .map_err(|fallback| format!("Failed to init default app state: {fallback}"))?;
            Ok((state, true))
        }
        Err(error) => Err(format!("Failed to init app state: {error}")),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();

    // Non-Windows single-instance guard (Windows keeps its named mutex in
    // main.rs). Must be registered before other plugins.
    #[cfg(not(windows))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        // The plugin fires during `Builder::build`, which can run before the
        // app `setup` creates the windows. Queueing on the main thread defers
        // the reveal until `setup` has finished, so the window exists.
        let handle = app.clone();
        if app
            .run_on_main_thread(move || crate::tray::show_main_window(&handle))
            .is_err()
        {
            tracing::warn!("Failed to queue main window reveal for a second instance");
        }
    }));

    // Non-Windows pickers run through the dialog plugin (Rust API only).
    #[cfg(not(windows))]
    let builder = builder.plugin(tauri_plugin_dialog::init());

    builder
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        // The macOS launcher argument is ignored on Windows; `None` args.
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .setup(|app| {
            let handle = app.handle();
            let default_app_data_dir = handle
                .path()
                .app_data_dir()
                .map_err(|e| format!("Failed to get app data directory: {e}"))?;

            // Start stderr logging immediately so bootstrap and data-directory
            // failures stay visible; the file layer is attached below, once the
            // active data directory is resolved, so files land in that directory
            // even after a data-directory move.
            let log_handle = match logging::init() {
                Ok(handle) => Some(handle),
                Err(err) => {
                    tracing::warn!("File logging unavailable this run: {err}");
                    None
                }
            };
            let mut fallback_occurred = false;
            let (resolved_data_dir, resolve_fallback) =
                data_dir::resolve_app_data_dir_checked(default_app_data_dir.clone());
            if resolve_fallback {
                fallback_occurred = true;
            }
            let migration_source =
                data_dir::migration_source(&default_app_data_dir, &resolved_data_dir);
            let app_data_dir =
                data_dir::migrate_data_if_needed(&migration_source, &resolved_data_dir);
            if app_data_dir != resolved_data_dir {
                fallback_occurred = true;
            }

            // Initialize shared state (DB + pipeline).
            let (mut state, state_fallback) =
                init_app_state(app_data_dir, default_app_data_dir)?;
            if state_fallback {
                fallback_occurred = true;
            }
            if !fallback_occurred && migration_source != state.app_data_dir {
                if let Err(e) = commands::reanchor_migrated_offline_paths(
                    &state.db,
                    &state.master_key,
                    &migration_source,
                    &state.app_data_dir,
                ) {
                    tracing::warn!("Failed to re-anchor migrated offline paths: {e}");
                }
            }

            // Attach the file layer to the active directory's logs folder. The
            // guard is kept on state so buffered logs flush on shutdown.
            if let Some(handle) = log_handle {
                match logging::attach_file_layer(&handle, &state.app_data_dir.join("logs")) {
                    Ok(guard) => state._log_guard = Some(guard),
                    Err(err) => tracing::warn!("Proceeding without file logging: {err}"),
                }
            }

            let db_path = state.app_data_dir.join("data").join("voxitype.db");
            tracing::info!(
                "Storage paths initialized: default_app_data_dir='{}', resolved_data_dir='{}', app_data_dir='{}', db_path='{}'",
                state.default_app_data_dir.display(),
                resolved_data_dir.display(),
                state.app_data_dir.display(),
                db_path.display()
            );
            data_dir::finish_startup(
                &state.default_app_data_dir,
                &state.app_data_dir,
                fallback_occurred,
            );

            // Load hotkey config from settings, replacing the platform-agnostic
            // seed with the platform default on first run.
            let hotkey_cfg = normalize_seeded_hotkey(&state.db);

            app.manage(state);
            app.manage(commands::FileJobState::default());

            // Windows have `create: false` in config to prevent webviews loading
            // before state is managed. Build them now: main first, then floating-widget.
            create_window_from_config(handle, MAIN_WINDOW_LABEL)?;
            create_window_from_config(handle, FLOATING_WIDGET_LABEL)?;

            apply_window_icon(handle);

            // Reconcile the persisted auto_start preference with the OS startup
            // entry. The DB is the source of truth; a failed apply is warned
            // only, never fatal, and retried on the next launch.
            let auto_start = SettingsManager::new(&handle.state::<AppStateInner>().db)
                .get::<bool>("auto_start")
                .ok()
                .flatten()
                .unwrap_or(false);
            if let Err(e) = commands::apply_autostart(handle, auto_start) {
                tracing::warn!("Autostart reconciliation failed: {e}");
            }

            // Advisory update check, gated on the auto_update setting. Runs after
            // the windows exist so the frontend's notice listener can attach.
            updater::spawn_startup_check(handle.clone());

            // System tray.
            if let Err(e) = tray::setup(handle) {
                tracing::warn!("Tray setup failed: {e}");
            }

            // Global hotkey. Persist whether registration succeeded so the
            // frontend can surface a notice on load: it is usually not listening
            // yet when setup runs, so an emitted event would be missed.
            let hotkey_unavailable = match hotkey::register(handle, &hotkey_cfg) {
                Ok(()) => false,
                Err(e) => {
                    tracing::warn!("Hotkey registration failed: {e}");
                    true
                }
            };
            let state = handle.state::<AppStateInner>();
            if let Err(e) =
                SettingsManager::new(&state.db).set("hotkey_unavailable", &hotkey_unavailable)
            {
                tracing::warn!("Failed to persist hotkey_unavailable: {e}");
            }

            // Floating widget: remember its position across drags and apply the
            // saved enabled/disabled state on launch.
            overlay::setup_persistence(handle);
            overlay::apply_enabled(handle, overlay::is_enabled(handle));
            overlay::start_idle_monitor(handle);

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::start_recording,
            commands::stop_recording,
            commands::pick_audio_files,
            commands::register_dropped_audio_files,
            commands::remove_queued_audio_file,
            commands::clear_queued_audio_files,
            commands::transcribe_file,
            commands::cancel_file_transcription,
            commands::pick_export_directory,
            commands::export_transcripts,
            commands::get_settings,
            commands::update_setting,
            commands::set_floating_widget_enabled,
            commands::reveal_floating_widget,
            commands::reset_widget_idle_timer,
            commands::ack_widget_hide,
            commands::ack_widget_reveal,
            commands::get_history,
            commands::search_history,
            commands::delete_history,
            commands::clear_history,
            commands::pin_history,
            commands::re_inject,
            commands::export_history,
            commands::get_dictionary,
            commands::add_dictionary_word,
            commands::update_dictionary_word,
            commands::set_dictionary_active,
            commands::delete_dictionary_word,
            commands::export_dictionary,
            commands::import_dictionary,
            commands::get_snippets,
            commands::add_snippet,
            commands::set_snippet_active,
            commands::delete_snippet,
            commands::get_per_app_modes,
            commands::set_per_app_mode,
            commands::delete_per_app_mode,
            commands::get_custom_modes,
            commands::create_custom_mode,
            commands::update_custom_mode,
            commands::delete_custom_mode,
            commands::test_custom_mode_prompt,
            commands::get_active_app,
            commands::list_running_apps,
            commands::set_hotkey,
            commands::get_microphones,
            commands::set_mic_meter,
            commands::get_app_info,
            commands::check_updates,
            commands::open_url,
            commands::pick_setup_file,
            commands::set_whisper_cpp_paths,
            commands::pick_data_directory,
            commands::set_data_directory,
            commands::restrict_data_directory,
            commands::get_data_directory,
            commands::restart_app,
            commands::test_groq_api,
            commands::test_stt_provider,
            commands::test_llm_provider,
            commands::fetch_llm_models,
            commands::test_whisper_cpp,
            commands::get_offline_catalog,
            commands::download_offline_item,
            commands::cancel_offline_download,
            commands::delete_offline_item,
            commands::activate_offline_item,
            commands::stop_whisper_server,
            commands::get_usage_stats,
        ])
        .on_window_event(|window, event| {
            if window.label() != MAIN_WINDOW_LABEL {
                return;
            }
            match event {
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    let _ = window.hide();
                }
                tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) => {
                    commands::record_native_audio_drop(&window.state::<AppStateInner>(), paths);
                }
                _ => {}
            }
        })
        .build(tauri::generate_context!())
        .expect("error while running tauri application")
        .run(|app_handle, event| {
            match event {
                tauri::RunEvent::Exit => {
                    if let Some(state) = app_handle.try_state::<AppStateInner>() {
                        state.widget_timer.shutdown();
                        state.whisper_server.shutdown();
                    }
                    // Release the clipboard owner before the process exits so
                    // X11 hands the current contents to a clipboard manager.
                    injection::clipboard::shutdown();
                }
                // macOS: clicking the dock icon while the main window is
                // hidden must bring it back (the window has no close-to-quit
                // behavior; CloseRequested only hides it).
                #[cfg(target_os = "macos")]
                tauri::RunEvent::Reopen { .. } => {
                    crate::tray::show_main_window(app_handle);
                }
                _ => {}
            }
        });
}

/// Create a webview window from its declaration in `tauri.conf.json`.
fn create_window_from_config<R: Runtime>(
    handle: &tauri::AppHandle<R>,
    label: &str,
) -> Result<tauri::WebviewWindow<R>, crate::error::AppError> {
    let config = handle
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == label)
        .ok_or_else(|| {
            crate::error::AppError::internal(format!("Window config for '{label}' not found"))
        })?;

    let builder = tauri::WebviewWindowBuilder::from_config(handle, config).map_err(|e| {
        crate::error::AppError::internal(format!(
            "Failed to init window builder for '{label}': {e}"
        ))
    })?;

    // The overlay is created hidden and shown once its page has loaded. This
    // must be backend-driven: WebKit suspends requestAnimationFrame while the
    // window is hidden, so a frontend-triggered reveal never runs on macOS or
    // Linux.
    let builder = if label == FLOATING_WIDGET_LABEL {
        builder.on_page_load(|window, payload| {
            if overlay::should_reveal_on_page_load(payload.event()) {
                overlay::reveal_if_enabled(window.app_handle());
            }
        })
    } else {
        builder
    };

    builder.build().map_err(|e| {
        crate::error::AppError::internal(format!("Failed to build window '{label}': {e}"))
    })
}

fn apply_window_icon<R: Runtime>(app: &tauri::AppHandle<R>) {
    let icon = match tauri::image::Image::from_bytes(include_bytes!("../icons/icon.png")) {
        Ok(icon) => icon,
        Err(e) => {
            tracing::warn!("Window icon load failed: {e}");
            return;
        }
    };

    for window in app.webview_windows().values() {
        if let Err(e) = window.set_icon(icon.clone()) {
            tracing::warn!("Window icon apply failed for {}: {e}", window.label());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing_subscriber::layer::SubscriberExt;

    #[test]
    fn test_init_app_state_fallback_preserves_guard() {
        let temp_dir =
            std::env::temp_dir().join(format!("voxitype_test_state_{}", uuid::Uuid::new_v4()));
        let default_dir = temp_dir.join("default");
        // An invalid directory path (file created where dir expected)
        let custom_invalid_dir = temp_dir.join("invalid_file");
        std::fs::create_dir_all(&default_dir).expect("failed to create default dir");
        std::fs::write(&custom_invalid_dir, b"not a dir").expect("failed to write file");

        let logs_dir = default_dir.join("logs");
        let (file_writer, guard) =
            logging::create_file_writer(&logs_dir).expect("create file writer");
        let subscriber = tracing_subscriber::registry().with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_target(false)
                .with_writer(file_writer),
        );

        let mut managed_state = None;
        tracing::subscriber::with_default(subscriber, || {
            let (mut state, fallback_occurred) =
                init_app_state(custom_invalid_dir.clone(), default_dir.clone())
                    .expect("init_app_state should fall back to default dir");

            assert!(fallback_occurred);
            assert_eq!(state.app_data_dir, default_dir);

            // Guard was not dropped during fallback and is attached to recovered state.
            state._log_guard = Some(guard);
            managed_state = Some(state);
        });

        // Drop state to flush non-blocking log worker thread.
        drop(managed_state);

        let error_record = default_dir.join("data_dir_error.txt");
        assert!(error_record.exists(), "data_dir_error.txt must be recorded");

        // Verify fallback log message was written to the log file in default_dir/logs.
        let entries = std::fs::read_dir(&logs_dir).expect("read logs dir");
        let mut found_log = false;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                let content = std::fs::read_to_string(&path).unwrap_or_default();
                if content.contains("Data directory failure") && content.contains("falling back to")
                {
                    found_log = true;
                    break;
                }
            }
        }
        let _ = std::fs::remove_dir_all(&temp_dir);
        assert!(
            found_log,
            "Fallback error message must be written to log file in default logs dir"
        );
    }

    #[test]
    fn test_app_state_inner_new_detects_unwritable_directory_before_db_open() {
        let temp_dir =
            std::env::temp_dir().join(format!("voxitype_test_toctou_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).expect("failed to create temp dir");

        let invalid_target = temp_dir.join("not_a_dir_file");
        std::fs::write(&invalid_target, b"dummy content").expect("write dummy file");

        let err = match AppStateInner::new(invalid_target.clone(), temp_dir.clone()) {
            Err(e) => e,
            Ok(_) => panic!("must fail validation before Database::open"),
        };

        assert_eq!(err.code, error::ErrorCode::DataDirectoryError);
        assert!(
            err.message.contains("not a directory") || err.message.contains("not writable"),
            "Error message must clearly identify directory issue: {}",
            err.message
        );

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn clear_seeded_whisper_binary_placeholder_is_idempotent_and_scoped() {
        const BINARY_PATH_SETTING: &str = "whisper_cpp_binary_path";
        let db = Database::open_in_memory().expect("open in-memory db");
        let settings = SettingsManager::new(&db);

        settings
            .set(BINARY_PATH_SETTING, &LEGACY_WHISPER_BINARY_PLACEHOLDER)
            .expect("seed legacy placeholder");
        clear_seeded_whisper_binary_placeholder(&db).expect("normalize");
        assert_eq!(
            settings.get::<String>(BINARY_PATH_SETTING).unwrap(),
            Some(String::new())
        );

        clear_seeded_whisper_binary_placeholder(&db).expect("normalize again");
        assert_eq!(
            settings.get::<String>(BINARY_PATH_SETTING).unwrap(),
            Some(String::new())
        );

        let real_path = "C:\\tools\\whisper-cli.exe";
        settings
            .set(BINARY_PATH_SETTING, &real_path.to_string())
            .expect("seed real path");
        clear_seeded_whisper_binary_placeholder(&db).expect("normalize with real path");
        assert_eq!(
            settings.get::<String>(BINARY_PATH_SETTING).unwrap(),
            Some(real_path.to_string())
        );
    }

    #[test]
    fn normalize_seeded_hotkey_replaces_only_the_untouched_seed() {
        let db = Database::open_in_memory().expect("open in-memory db");

        // A fresh database carries the schema seed.
        let cfg = normalize_seeded_hotkey(&db);
        #[cfg(target_os = "macos")]
        assert_eq!(cfg.key, "Super+Shift+Space");
        #[cfg(not(target_os = "macos"))]
        assert_eq!(cfg.key, "Ctrl+Space");

        // A user-chosen accelerator survives untouched.
        let chosen = HotkeyConfig {
            key: "Alt+H".to_string(),
            mode: hotkey::HotkeyMode::Toggle,
        };
        SettingsManager::new(&db).set("hotkey", &chosen).unwrap();
        let cfg = normalize_seeded_hotkey(&db);
        assert_eq!(cfg.key, "Alt+H");
        assert_eq!(cfg.mode, hotkey::HotkeyMode::Toggle);
    }
}
