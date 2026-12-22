//! Microphone, hotkey, app-info, file picker, and update commands.

use std::path::{Path, PathBuf};

use serde_json::Value;
use tauri::{AppHandle, Manager, Runtime, State};

use crate::audio::{AudioConfig, DeviceInfo};
pub use crate::data_dir::DataDirectoryStatus;
use crate::error::AppError;
use crate::hotkey;
use crate::storage::SettingsManager;
use crate::stt::{SttConfig, SttEngine, WhisperCppConfig};
use crate::AppStateInner;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[tauri::command]
pub fn get_microphones() -> std::result::Result<Vec<DeviceInfo>, AppError> {
    crate::audio::device::list_input_devices()
}

/// Emit interval for the onboarding meter. The frontend re-renders on each
/// `audio_level` event, so throttling to ten per second keeps it smooth.
const MIC_METER_INTERVAL_MS: u64 = 100;

/// Start or stop the onboarding microphone level meter.
///
/// The meter runs outside the Recording state so the onboarding step can show
/// a live level. It must never coexist with a recording: two emitters on
/// `audio_level` would fight, so a start is refused while the pipeline is
/// Recording or Processing. A stop is always allowed: it only reduces
/// activity, and refusing it could strand a meter that raced a recording.
#[tauri::command]
pub async fn set_mic_meter<R: Runtime>(
    app: AppHandle<R>,
    enabled: bool,
    device: Option<String>,
) -> std::result::Result<(), AppError> {
    let state = app.state::<AppStateInner>();
    if !enabled {
        stop_mic_meter(&app);
        return Ok(());
    }
    if matches!(
        state.pipeline.state_tag(),
        crate::pipeline::AppStateTag::Recording | crate::pipeline::AppStateTag::Processing
    ) {
        return Err(AppError::work_in_progress(
            "Cannot start the microphone meter while recording",
        ));
    }
    enable_mic_meter(&app, device).await
}

/// Open the meter capture and start its emitter. A failed open stops the meter;
/// a commit rejected as superseded or blocked by a recording is not an error.
async fn enable_mic_meter<R: Runtime>(
    app: &AppHandle<R>,
    device: Option<String>,
) -> std::result::Result<(), AppError> {
    let state = app.state::<AppStateInner>();
    let device = device
        .filter(|d| !d.trim().is_empty())
        .unwrap_or_else(|| "default".to_string());
    super::check_len("mic meter device", &device, super::MAX_IDENTIFIER_LEN)?;

    let gen = state.mic_meter.begin_start();
    let config = AudioConfig {
        mic_device: device,
        ..Default::default()
    };
    // Device initialization is blocking; keep it off the async worker threads.
    let opened =
        tokio::task::spawn_blocking(move || crate::audio::AudioCaptureImpl::open_stream(&config))
            .await
            .map_err(|e| AppError::audio(format!("Mic meter open task failed: {e}")))?;
    let capture = match opened {
        Ok(capture) => capture,
        Err(e) => {
            state.mic_meter.stop();
            return Err(e);
        }
    };
    // Read the pipeline state immediately before committing: a recording may
    // have started while the device was opening, in which case the capture
    // must not be installed beside it.
    let recording_active = matches!(
        state.pipeline.state_tag(),
        crate::pipeline::AppStateTag::Recording | crate::pipeline::AppStateTag::Processing
    );
    // A rejected commit means the request was superseded, stopped, or blocked
    // by a recording in the meantime; that is not an error.
    if state.mic_meter.commit(gen, capture, recording_active) {
        spawn_mic_meter_emitter(app.clone(), gen);
    }
    Ok(())
}

/// Stop the onboarding microphone meter if one is running. Called before a
/// recording starts so the two never emit `audio_level` at the same time.
pub fn stop_mic_meter<R: Runtime>(app: &AppHandle<R>) {
    app.state::<AppStateInner>().mic_meter.stop();
}

/// Stream the meter's level until it is stopped, throttled to
/// [`MIC_METER_INTERVAL_MS`]. `my_generation` is the start request this emitter
/// belongs to: a superseded emitter exits on the generation change even when a
/// fast stop-then-start flipped `is_active()` back to true before it woke.
fn spawn_mic_meter_emitter<R: Runtime>(app: AppHandle<R>, my_generation: u64) {
    tauri::async_runtime::spawn(async move {
        loop {
            {
                let state = app.state::<AppStateInner>();
                if state.mic_meter.generation() != my_generation || !state.mic_meter.is_active() {
                    break;
                }
                crate::events::emit_audio_level(&app, state.mic_meter.level());
            }
            tokio::time::sleep(std::time::Duration::from_millis(MIC_METER_INTERVAL_MS)).await;
        }
    });
}

#[tauri::command]
pub fn set_hotkey<R: Runtime>(
    app: AppHandle<R>,
    key: String,
    mode: String,
) -> std::result::Result<(), AppError> {
    let hk_mode = parse_hotkey_mode(&mode)?;
    let new_cfg = hotkey::HotkeyConfig { key, mode: hk_mode };
    let state = app.state::<AppStateInner>();
    let old_cfg = SettingsManager::new(&state.db)
        .get::<hotkey::HotkeyConfig>("hotkey")
        .ok()
        .flatten();

    hotkey::rebind(&app, &new_cfg, old_cfg.as_ref(), || {
        SettingsManager::new(&state.db).set("hotkey", &new_cfg)
    })?;

    // `rebind` returning Ok is not proof the accelerator is registered: the
    // identical-accelerator path is a no-op that registers nothing. Clear the
    // startup-unavailable flag only when the plugin confirms registration.
    if hotkey::is_registered(&app, &new_cfg.key) {
        SettingsManager::new(&state.db).set("hotkey_unavailable", &false)?;
    }
    Ok(())
}

/// Parse a hotkey mode id from the frontend. An unknown value is rejected
/// rather than silently coerced to push-to-talk.
fn parse_hotkey_mode(mode: &str) -> std::result::Result<hotkey::HotkeyMode, AppError> {
    match mode {
        "ptt" => Ok(hotkey::HotkeyMode::Ptt),
        "toggle" => Ok(hotkey::HotkeyMode::Toggle),
        other => Err(AppError::invalid_input(format!(
            "Unknown hotkey mode '{other}'"
        ))),
    }
}

#[tauri::command]
pub fn get_app_info<R: Runtime>(app: AppHandle<R>) -> Value {
    let state = app.state::<AppStateInner>();
    let db_path = state.app_data_dir.join("data").join("voxitype.db");
    serde_json::json!({
        "name": "VoxiType",
        "version": app.package_info().version.to_string(),
        "tauri": "2",
        "platform": std::env::consts::OS,
        "is_wayland": std::env::var("XDG_SESSION_TYPE")
            .is_ok_and(|v| v.eq_ignore_ascii_case("wayland")),
        "data_dir": state.app_data_dir.to_string_lossy(),
        "db_path": db_path.to_string_lossy(),
    })
}

#[tauri::command]
pub async fn check_updates<R: Runtime>(
    app: AppHandle<R>,
) -> std::result::Result<crate::updater::UpdateInfo, AppError> {
    let current = app.package_info().version.to_string();
    crate::updater::check(&current).await
}

#[tauri::command]
pub fn open_url(url: String) -> std::result::Result<(), AppError> {
    let url = validate_open_url(&url)?;
    // `that_detached` is the only entry point that honors the crate's
    // `shellexecute-on-windows` feature, which routes through ShellExecuteExW
    // instead of `cmd /c start` (removing the command-line percent-expansion
    // surface). `open::that` always builds the cmd command line.
    open::that_detached(&url)
        .map_err(|e| AppError::internal(format!("Failed to open URL: {e}")))?;
    Ok(())
}

/// Only allow http(s) URLs to a fixed host allowlist. The OS shell handler
/// honors `file://`, `smb://`, and bare local paths, so rejecting those
/// prevents launching arbitrary executables.
///
/// The host is read from a real URL parse rather than a hand-rolled split: an
/// `@` inside a fragment or query (`https://evil.com#@github.com`) would be
/// misread as userinfo and let an attacker-supplied host pass the allowlist.
/// The canonicalized `Url` is returned so exactly what was validated is opened.
pub(crate) fn validate_open_url(url: &str) -> std::result::Result<String, AppError> {
    // Reject raw backslashes before parsing: the `url` crate normalizes `\` to
    // `/` for special schemes, so `https://evil.com\@github.com` would parse as
    // host `github.com` after normalization.
    if url.contains('\\') {
        return Err(AppError::internal(
            "Refused URL: backslash not permitted in URL",
        ));
    }
    let parsed =
        url::Url::parse(url).map_err(|e| AppError::internal(format!("Invalid URL: {e}")))?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(AppError::internal(format!(
                "Refused URL with scheme '{other}': only http/https allowed"
            )));
        }
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| AppError::internal("Invalid URL: missing host"))?;
    const ALLOWED: &[&str] = &[
        "console.groq.com",
        "elevenlabs.io",
        "console.deepgram.com",
        "platform.openai.com",
        "console.anthropic.com",
        "aistudio.google.com",
        "openrouter.ai",
        "platform.deepseek.com",
        "console.mistral.ai",
        "cloud.cerebras.ai",
        "github.com",
        "huggingface.co",
    ];
    // The url crate lowercases the host for special (http/https) schemes, so a
    // direct compare against the lowercase allowlist is sufficient.
    if !ALLOWED.contains(&host) {
        return Err(AppError::internal(format!(
            "Refused URL to host '{host}': not in allowlist"
        )));
    }
    Ok(parsed.to_string())
}

/// Re-sync the floating widget after its page mounts. The window itself is
/// revealed by the page-load hook; this call marks readiness and re-emits the
/// current pipeline state so a reloaded widget rehydrates.
#[tauri::command]
pub fn reveal_floating_widget<R: Runtime>(app: AppHandle<R>) -> std::result::Result<(), AppError> {
    crate::overlay::reveal_if_enabled(&app);
    Ok(())
}

/// Reset the floating-widget idle timeout timer upon pointer activity (hover, click, hold).
#[tauri::command]
pub fn reset_widget_idle_timer<R: Runtime>(app: AppHandle<R>) -> std::result::Result<(), AppError> {
    crate::overlay::reset_idle_timer_and_reconcile(&app);
    Ok(())
}

/// Acknowledge from the frontend that the floating widget hide animation has completed.
#[tauri::command]
pub fn ack_widget_hide<R: Runtime>(
    app: AppHandle<R>,
    id: u64,
) -> std::result::Result<(), AppError> {
    crate::overlay::acknowledge_hide(&app, id);
    Ok(())
}

/// Acknowledge from the frontend that the floating widget processed the reveal
/// request. The reveal watchdog treats a missing ACK as an unresponsive renderer.
#[tauri::command]
pub fn ack_widget_reveal<R: Runtime>(
    app: AppHandle<R>,
    id: u64,
) -> std::result::Result<(), AppError> {
    crate::overlay::acknowledge_reveal(&app, id);
    Ok(())
}

#[tauri::command]
pub async fn pick_setup_file<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppStateInner>,
    kind: String,
) -> std::result::Result<Option<String>, AppError> {
    let picked = pick_gated_files(&app, &state, &kind, 1).await?;
    Ok(picked.into_iter().next())
}

/// Opens the native file dialog and remembers every selected file as an
/// accepted path for `kind`. A cancelled dialog keeps the previous selection;
/// selecting more than `max_files` is refused before anything is remembered.
pub(crate) async fn pick_gated_files<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppStateInner,
    kind: &str,
    max_files: usize,
) -> std::result::Result<Vec<String>, AppError> {
    let picked = {
        let kind = kind.to_string();
        let multiple = max_files > 1;
        let app = app.clone();
        tokio::task::spawn_blocking(move || pick_setup_file_blocking(&app, &kind, multiple))
            .await
            .map_err(|e| AppError::internal(format!("File picker failed: {e}")))??
    };
    if picked.len() > max_files {
        return Err(AppError::invalid_input(format!(
            "Select at most {max_files} files at a time"
        )));
    }
    let mut canonical_paths = Vec::with_capacity(picked.len());
    for path in &picked {
        let canonical = Path::new(path)
            .canonicalize()
            .map_err(|e| AppError::internal(format!("Failed to canonicalize picked path: {e}")))?;
        if canonical.is_dir() {
            return Err(AppError::internal("Selected path cannot be a directory"));
        }
        canonical_paths.push(canonical);
    }
    let clean = canonical_paths
        .iter()
        .map(|p| canonical_to_clean_string(p))
        .collect();
    if !canonical_paths.is_empty() {
        if kind == PICKER_KIND_AUDIO_FILE {
            append_picker_paths(state, kind, canonical_paths, max_files)?;
        } else {
            remember_picker_paths(state, kind, canonical_paths);
        }
    }
    Ok(clean)
}

/// Picker kinds that gate whisper.cpp path settings.
const PICKER_KIND_BINARY: &str = "whisper_binary";
const PICKER_KIND_MODEL: &str = "whisper_model";
const PICKER_KIND_DATA_DIRECTORY: &str = "data_directory";
pub(crate) const PICKER_KIND_AUDIO_FILE: &str = "audio_file";

pub(super) fn canonical_to_clean_string(path: &Path) -> String {
    let s = path.to_string_lossy();
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        stripped.to_string()
    } else {
        s.into_owned()
    }
}

pub(crate) fn remember_picker_paths(state: &AppStateInner, kind: &str, canonical: Vec<PathBuf>) {
    match state.last_picker_dirs.lock() {
        Ok(mut dirs) => {
            dirs.insert(kind.to_string(), canonical);
        }
        Err(_) => {
            tracing::warn!("Picker directory state poisoned; next gated write may be refused")
        }
    }
}

/// Append deduplicated canonical paths to `last_picker_dirs[kind]` up to `max_files`.
/// Rejects before mutating state if the new unique paths would exceed `max_files`.
pub(crate) fn append_picker_paths(
    state: &AppStateInner,
    kind: &str,
    canonical: Vec<PathBuf>,
    max_files: usize,
) -> std::result::Result<Vec<String>, AppError> {
    let mut dirs = state
        .last_picker_dirs
        .lock()
        .map_err(|_| AppError::internal("Internal picker state unavailable"))?;
    let existing = dirs.get(kind).map(Vec::as_slice).unwrap_or(&[]);
    let mut new_paths = Vec::with_capacity(canonical.len());
    for path in canonical {
        if !existing.contains(&path) && !new_paths.contains(&path) {
            new_paths.push(path);
        }
    }
    if existing.len().saturating_add(new_paths.len()) > max_files {
        return Err(AppError::invalid_input(format!(
            "Select at most {max_files} files at a time"
        )));
    }
    let added_clean = new_paths
        .iter()
        .map(|p| canonical_to_clean_string(p))
        .collect();
    dirs.entry(kind.to_string()).or_default().extend(new_paths);
    Ok(added_clean)
}

pub(crate) fn remove_picker_path(state: &AppStateInner, kind: &str, path: &str) {
    let canonical_target = Path::new(path).canonicalize().ok();
    match state.last_picker_dirs.lock() {
        Ok(mut dirs) => {
            if let Some(paths) = dirs.get_mut(kind) {
                paths.retain(|stored| {
                    let matches_canonical = canonical_target
                        .as_ref()
                        .is_some_and(|target| target == stored);
                    !matches_canonical && canonical_to_clean_string(stored) != path
                });
            }
        }
        Err(_) => {
            tracing::warn!("Picker directory state poisoned; could not remove queued path")
        }
    }
}

pub(crate) fn clear_picker_paths(state: &AppStateInner, kind: &str) {
    match state.last_picker_dirs.lock() {
        Ok(mut dirs) => {
            dirs.remove(kind);
        }
        Err(_) => {
            tracing::warn!("Picker directory state poisoned; could not clear queued paths")
        }
    }
}

/// A path is acceptable only when a dialog result of `kind` exists and the
/// path canonicalizes to the exact same canonical path selected by the user.
/// Canonicalizing resolves `..` traversal and case differences on Windows; a
/// missing file fails `canonicalize` and is rejected outright.
fn path_matches_picker_path(expected: Option<&Path>, path: &str) -> bool {
    let Some(expected) = expected else {
        return false;
    };
    match Path::new(path).canonicalize() {
        Ok(candidate) => candidate == expected,
        Err(_) => false,
    }
}

pub(crate) fn ensure_picker_backed_path(
    state: &AppStateInner,
    kind: &str,
    path: &str,
) -> std::result::Result<(), AppError> {
    let dirs = state
        .last_picker_dirs
        .lock()
        .map_err(|_| AppError::internal("Internal picker state unavailable"))?;
    let mut accepted = dirs.get(kind).into_iter().flatten();
    if accepted.any(|p| path_matches_picker_path(Some(p), path)) {
        Ok(())
    } else {
        Err(AppError::internal(format!(
            "Refused {kind} path: it was not selected via the setup file dialog"
        )))
    }
}

/// Selects a directory. `set_data_directory` only accepts this dialog's result.
#[tauri::command]
pub async fn pick_data_directory<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppStateInner>,
    jobs: State<'_, super::file_transcription::FileJobState>,
) -> std::result::Result<Option<String>, AppError> {
    // One native dialog at a time: a rapid second click returns no folder
    // instead of stacking another explorer window.
    let Some(_picking) = jobs.begin_picking() else {
        return Ok(None);
    };
    let picker_app = app.clone();
    let picked = tokio::task::spawn_blocking(move || {
        pick_directory_blocking(&picker_app, DATA_DIRECTORY_TITLE)
    })
    .await
    .map_err(|e| AppError::internal(format!("Folder picker failed: {e}")))??;
    if let Some(path) = &picked {
        let canonical = Path::new(path)
            .canonicalize()
            .map_err(|e| AppError::data_directory(format!("Invalid selected directory: {e}")))?;
        let clean = canonical_to_clean_string(&canonical);
        remember_picker_paths(&state, PICKER_KIND_DATA_DIRECTORY, vec![canonical]);
        return Ok(Some(clean));
    }
    Ok(None)
}

const DATA_DIRECTORY_TITLE: &str = "Select VoxiType data directory";

#[tauri::command]
/// Writes the data-directory marker only; the new directory takes effect after
/// application restart, when startup resolves the marker before opening storage.
pub fn set_data_directory(
    state: State<'_, AppStateInner>,
    path: String,
) -> std::result::Result<(), AppError> {
    ensure_picker_backed_path(&state, PICKER_KIND_DATA_DIRECTORY, &path)?;
    crate::data_dir::write_marker(
        &state.default_app_data_dir,
        &state.app_data_dir,
        Path::new(&path),
    )?;
    crate::data_dir::clear_error(&state.default_app_data_dir);
    Ok(())
}

#[tauri::command]
/// Restrict a picked directory to the current user, then write the marker.
///
/// Offered as an explicit second step: rewriting another folder's permissions
/// is a change the user should agree to, so `set_data_directory` fails with
/// `DataDirectoryAcl` and the frontend asks before calling this.
pub fn restrict_data_directory(
    state: State<'_, AppStateInner>,
    path: String,
) -> std::result::Result<(), AppError> {
    ensure_picker_backed_path(&state, PICKER_KIND_DATA_DIRECTORY, &path)?;
    crate::data_dir_acl::restrict_to_current_user(Path::new(&path))?;
    set_data_directory(state, path)
}

#[tauri::command]
pub fn get_data_directory(state: State<'_, AppStateInner>) -> crate::data_dir::DataDirectoryStatus {
    crate::data_dir::get_status(&state.default_app_data_dir, &state.app_data_dir)
}

/// Refuse a restart while work would be lost, unless `force` is set.
///
/// A file-transcription job or a dictation that is recording/processing both
/// lose partial work on restart. Returning `WorkInProgress` lets the frontend
/// ask for confirmation and retry with `force = true`.
pub(crate) fn ensure_restartable(
    pipeline: &crate::pipeline::PipelineOrchestrator,
    jobs: &super::file_transcription::FileJobState,
    downloads: &crate::offline::OfflineDownloadState,
    force: bool,
) -> std::result::Result<(), AppError> {
    if force {
        return Ok(());
    }
    let recording = matches!(
        pipeline.state_tag(),
        crate::pipeline::AppStateTag::Recording | crate::pipeline::AppStateTag::Processing
    );
    if jobs.is_running() || recording || downloads.is_active() {
        return Err(AppError::work_in_progress(
            "A transcription, recording, or offline download is in progress. Restart anyway?",
        ));
    }
    Ok(())
}

#[tauri::command]
pub fn restart_app(
    app: AppHandle,
    jobs: State<'_, super::file_transcription::FileJobState>,
    force: Option<bool>,
) -> std::result::Result<(), AppError> {
    let state = app.state::<AppStateInner>();
    ensure_restartable(
        &state.pipeline,
        &jobs,
        &state.offline_downloads,
        force.unwrap_or(false),
    )?;
    tracing::info!("Restarting application via restart_app command");
    app.restart();
}

/// Open the native folder picker. Windows uses PowerShell; other platforms
/// use the dialog plugin's Rust API (no IPC round trip, no npm package).
pub(super) fn pick_directory_blocking<R: Runtime>(
    app: &AppHandle<R>,
    title: &str,
) -> std::result::Result<Option<String>, AppError> {
    platform_picker::pick_directory(app, title)
}

#[cfg(windows)]
mod platform_picker {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    use tauri::{AppHandle, Runtime};

    use super::{CREATE_NO_WINDOW, PICKER_KIND_AUDIO_FILE};
    use crate::error::AppError;

    pub(super) fn pick_directory<R: Runtime>(
        _app: &AppHandle<R>,
        title: &str,
    ) -> std::result::Result<Option<String>, AppError> {
        let script = r#"
Add-Type -AssemblyName System.Windows.Forms
$dialog = New-Object System.Windows.Forms.FolderBrowserDialog
$dialog.Description = $env:VX_PICK_TITLE
$dialog.ShowNewFolderButton = $true
if ($dialog.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {
    [Console]::Out.Write($dialog.SelectedPath)
}
"#;
        let mut command = Command::new("powershell.exe");
        command
            .args([
                "-NoProfile",
                "-STA",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                script,
            ])
            .env("VX_PICK_TITLE", title);
        command.creation_flags(CREATE_NO_WINDOW);
        let output = command
            .output()
            .map_err(|e| AppError::internal(format!("Failed to open folder picker: {e}")))?;
        if !output.status.success() {
            return Err(AppError::internal(format!(
                "Folder picker failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Ok((!path.is_empty()).then_some(path))
    }

    pub(super) fn pick_files<R: Runtime>(
        _app: &AppHandle<R>,
        kind: &str,
        multiple: bool,
    ) -> std::result::Result<Vec<String>, AppError> {
        let (title, filter) = match kind {
            "whisper_binary" => (
                "Select whisper-cli.exe",
                "whisper-cli.exe|whisper-cli.exe|Executable files (*.exe)|*.exe|All files (*.*)|*.*",
            ),
            "whisper_model" => (
                "Select whisper.cpp GGML model",
                "GGML model files (ggml-*.bin)|ggml-*.bin|Binary model files (*.bin)|*.bin|All files (*.*)|*.*",
            ),
            PICKER_KIND_AUDIO_FILE => (
                "Select an audio file to transcribe",
                "Audio files|*.mp3;*.wav;*.m4a;*.aac;*.flac;*.ogg;*.oga|All files (*.*)|*.*",
            ),
            _ => return Err(AppError::internal("Unknown setup file picker kind")),
        };

        let script = r#"
Add-Type -AssemblyName System.Windows.Forms
$dialog = New-Object System.Windows.Forms.OpenFileDialog
$dialog.Title = $env:VX_PICK_TITLE
$dialog.Filter = $env:VX_PICK_FILTER
$dialog.CheckFileExists = $true
$dialog.Multiselect = $env:VX_PICK_MULTIPLE -eq '1'
if ($dialog.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {
    [Console]::Out.Write($dialog.FileNames -join "`n")
}
"#;

        let mut command = Command::new("powershell.exe");
        command
            .args([
                "-NoProfile",
                "-STA",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                script,
            ])
            .env("VX_PICK_TITLE", title)
            .env("VX_PICK_FILTER", filter)
            .env("VX_PICK_MULTIPLE", if multiple { "1" } else { "0" });
        command.creation_flags(CREATE_NO_WINDOW);

        let output = command
            .output()
            .map_err(|e| AppError::internal(format!("Failed to open file picker: {e}")))?;
        if !output.status.success() {
            return Err(AppError::internal(format!(
                "File picker failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }

        Ok(String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect())
    }
}

#[cfg(not(windows))]
mod platform_picker {
    use tauri::{AppHandle, Runtime};
    use tauri_plugin_dialog::DialogExt;

    use super::PICKER_KIND_AUDIO_FILE;
    use crate::error::AppError;

    pub(super) fn pick_directory<R: Runtime>(
        app: &AppHandle<R>,
        title: &str,
    ) -> std::result::Result<Option<String>, AppError> {
        let picked = app.dialog().file().set_title(title).blocking_pick_folder();
        match picked {
            Some(path) => path
                .into_path()
                .map(|p| Some(p.to_string_lossy().into_owned()))
                .map_err(|e| AppError::internal(format!("Folder picker path invalid: {e}"))),
            None => Ok(None),
        }
    }

    pub(super) fn pick_files<R: Runtime>(
        app: &AppHandle<R>,
        kind: &str,
        multiple: bool,
    ) -> std::result::Result<Vec<String>, AppError> {
        let (title, extensions): (&str, Vec<&str>) = match kind {
            "whisper_binary" => ("Select whisper-cli", vec![]),
            "whisper_model" => ("Select whisper.cpp GGML model", vec!["bin"]),
            PICKER_KIND_AUDIO_FILE => (
                "Select an audio file to transcribe",
                vec!["mp3", "wav", "m4a", "aac", "flac", "ogg", "oga"],
            ),
            _ => return Err(AppError::internal("Unknown setup file picker kind")),
        };
        let mut dialog = app.dialog().file().set_title(title);
        if !extensions.is_empty() {
            dialog = dialog.add_filter("Supported files", &extensions);
        }
        let picked = if multiple {
            dialog.blocking_pick_files().unwrap_or_default()
        } else {
            dialog.blocking_pick_file().into_iter().collect()
        };
        let mut out = Vec::with_capacity(picked.len());
        for path in picked {
            let p = path
                .into_path()
                .map_err(|e| AppError::internal(format!("File picker path invalid: {e}")))?;
            out.push(p.to_string_lossy().into_owned());
        }
        Ok(out)
    }
}

/// Persist whisper.cpp paths atomically after validating both.
///
/// Both paths must resolve to the exact canonical files selected
/// via the native setup dialog in this session.
#[tauri::command]
pub fn set_whisper_cpp_paths(
    state: State<'_, AppStateInner>,
    binary_path: Option<String>,
    model_path: Option<String>,
) -> std::result::Result<(), AppError> {
    // Validate both paths first so failure leaves existing settings untouched.
    let canonical_binary = if let Some(binary) = &binary_path {
        ensure_picker_backed_path(&state, PICKER_KIND_BINARY, binary)?;
        let canonical = Path::new(binary).canonicalize().map_err(|e| {
            AppError::stt(format!("Failed to canonicalize whisper binary path: {e}"))
        })?;
        if canonical.is_dir() {
            return Err(AppError::stt("Whisper binary path cannot be a directory"));
        }
        Some(canonical_to_clean_string(&canonical))
    } else {
        None
    };

    let canonical_model = if let Some(model) = &model_path {
        ensure_picker_backed_path(&state, PICKER_KIND_MODEL, model)?;
        let canonical = Path::new(model).canonicalize().map_err(|e| {
            AppError::stt(format!("Failed to canonicalize whisper model path: {e}"))
        })?;
        if canonical.is_dir() {
            return Err(AppError::stt("Whisper model path cannot be a directory"));
        }
        Some(canonical_to_clean_string(&canonical))
    } else {
        None
    };

    store_whisper_paths(state.inner(), canonical_binary, canonical_model)
}

/// Persist the canonical whisper.cpp paths, sealing the binary path into a
/// picker-issued token under the master key.
///
/// The token is written only here (never through `update_setting`) so the
/// engine builder can later confirm the stored binary is the one the user
/// picked. A missing binary leaves any prior token untouched.
fn store_whisper_paths(
    state: &AppStateInner,
    canonical_binary: Option<String>,
    canonical_model: Option<String>,
) -> std::result::Result<(), AppError> {
    let binary_json = canonical_binary
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;
    let model_json = canonical_model
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;
    let token_json = canonical_binary
        .as_ref()
        .map(|path| crate::crypto::seal_token(path, &state.master_key))
        .transpose()?
        .map(|token| serde_json::to_string(&token))
        .transpose()?;

    let mut entries = Vec::with_capacity(3);
    if let Some(ref val) = binary_json {
        entries.push(("whisper_cpp_binary_path", val.as_str()));
    }
    if let Some(ref val) = model_json {
        entries.push(("whisper_cpp_model_path", val.as_str()));
    }
    if let Some(ref val) = token_json {
        entries.push((super::runtime::WHISPER_BINARY_TOKEN_KEY, val.as_str()));
    }

    SettingsManager::new(&state.db).set_raw_batch(&entries)?;
    Ok(())
}

/// Returns the selected paths; empty when cancelled.
fn pick_setup_file_blocking<R: Runtime>(
    app: &AppHandle<R>,
    kind: &str,
    multiple: bool,
) -> std::result::Result<Vec<String>, AppError> {
    platform_picker::pick_files(app, kind, multiple)
}

pub(crate) fn resolve_test_api_key(
    state: &AppStateInner,
    api_key: Option<String>,
) -> std::result::Result<String, AppError> {
    match api_key.as_deref().map(str::trim) {
        Some(k) if !k.is_empty() => Ok(k.to_string()),
        _ => {
            let key = super::runtime::decrypted_api_key(state)?;
            if key.trim().is_empty() {
                return Err(AppError::api_key_missing("Groq API key is not set"));
            }
            Ok(key)
        }
    }
}

pub(crate) async fn check_groq_api_key(api_key: &str) -> std::result::Result<(), AppError> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err(AppError::api_key_missing("Groq API key is not set"));
    }
    let client = crate::util::api_http_client()?;
    let resp = client
        .get("https://api.groq.com/openai/v1/models")
        .bearer_auth(key)
        .send()
        .await
        .map_err(|e| AppError::stt(format!("Network error: {e}")))?;

    match resp.status() {
        reqwest::StatusCode::OK => Ok(()),
        reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN => Err(AppError::new(
            crate::error::ErrorCode::SttApiKeyInvalid,
            "Invalid Groq API key",
        )),
        status => Err(AppError::stt(format!("Groq API returned {status}"))),
    }
}

#[tauri::command]
pub async fn test_groq_api(
    state: State<'_, AppStateInner>,
    api_key: Option<String>,
) -> std::result::Result<(), AppError> {
    let api_key = resolve_test_api_key(&state, api_key)?;
    check_groq_api_key(&api_key).await
}

#[tauri::command]
pub async fn test_whisper_cpp(
    state: State<'_, AppStateInner>,
    binary_path: String,
    model_path: String,
    language: String,
    threads: u32,
) -> std::result::Result<(), AppError> {
    // Same gate as set_whisper_cpp_paths: never execute a binary that did
    // not come from the native setup dialog.
    ensure_picker_backed_path(&state, PICKER_KIND_BINARY, &binary_path)?;
    ensure_picker_backed_path(&state, PICKER_KIND_MODEL, &model_path)?;

    let canonical_binary = Path::new(&binary_path)
        .canonicalize()
        .map_err(|e| AppError::stt(format!("Failed to canonicalize whisper binary path: {e}")))?;
    if canonical_binary.is_dir() {
        return Err(AppError::stt("Whisper binary path cannot be a directory"));
    }
    let canonical_model = Path::new(&model_path)
        .canonicalize()
        .map_err(|e| AppError::stt(format!("Failed to canonicalize whisper model path: {e}")))?;

    let engine = crate::stt::whisper_cpp::WhisperCppEngine::new(WhisperCppConfig {
        binary_path: canonical_to_clean_string(&canonical_binary),
        model_path: canonical_to_clean_string(&canonical_model),
        threads: super::runtime::clamp_whisper_threads(threads),
    });
    let config = SttConfig {
        language,
        initial_prompt: None,
        hotwords: Vec::new(),
        temperature: 0.0,
        include_timestamps: false,
    };
    let silence = vec![0.0; 16_000];
    engine.transcribe(&silence, &config).await.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hotkey_mode_accepts_known_and_rejects_unknown() {
        assert_eq!(parse_hotkey_mode("ptt").unwrap(), hotkey::HotkeyMode::Ptt);
        assert_eq!(
            parse_hotkey_mode("toggle").unwrap(),
            hotkey::HotkeyMode::Toggle
        );
        let err = parse_hotkey_mode("hold").unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::InvalidInput);
    }

    #[test]
    fn ensure_restartable_refuses_when_recording_and_force_overrides() {
        let pipeline = crate::pipeline::PipelineOrchestrator::new();
        let jobs = crate::commands::FileJobState::default();
        let downloads = crate::offline::OfflineDownloadState::new();
        // Idle pipeline, no job: restart allowed.
        assert!(ensure_restartable(&pipeline, &jobs, &downloads, false).is_ok());

        pipeline
            .apply(crate::pipeline::StateEvent::StartRecording {
                active_app: None,
                active_window_id: None,
            })
            .unwrap();
        let err = ensure_restartable(&pipeline, &jobs, &downloads, false).unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::WorkInProgress);
        // force bypasses the guard.
        assert!(ensure_restartable(&pipeline, &jobs, &downloads, true).is_ok());
    }

    #[test]
    fn ensure_restartable_refuses_when_file_job_running() {
        let pipeline = crate::pipeline::PipelineOrchestrator::new();
        let jobs = crate::commands::FileJobState::default();
        let downloads = crate::offline::OfflineDownloadState::new();
        let _guard = jobs.begin_picking(); // does not set running
        assert!(ensure_restartable(&pipeline, &jobs, &downloads, false).is_ok());
        // begin() marks a job running.
        let _job = jobs.begin().unwrap();
        let err = ensure_restartable(&pipeline, &jobs, &downloads, false).unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::WorkInProgress);
    }

    #[test]
    fn allows_allowed_https_hosts() {
        assert!(validate_open_url("https://console.groq.com").is_ok());
        assert!(validate_open_url("https://github.com/ggml-org/whisper.cpp").is_ok());
        assert!(validate_open_url("https://huggingface.co/ggerganov/whisper.cpp").is_ok());
    }

    #[test]
    fn rejects_non_http_schemes() {
        assert!(validate_open_url("file:///C:/Windows/System32/cmd.exe").is_err());
        assert!(validate_open_url("smb://attacker/share/payload.lnk").is_err());
        assert!(validate_open_url("C:\\Windows\\System32\\cmd.exe").is_err());
    }

    #[test]
    fn rejects_unallowed_hosts() {
        assert!(validate_open_url("https://evil.com").is_err());
        assert!(validate_open_url("https://github.com.evil.com").is_err());
    }

    #[test]
    fn strips_userinfo_and_port() {
        assert!(validate_open_url("https://user:pass@github.com:443/repo").is_ok());
        assert!(validate_open_url("https://user@evil.com").is_err());
    }

    #[test]
    fn rejects_backslash_authority_ambiguity() {
        assert!(validate_open_url(r"https://evil.com\@github.com").is_err());
        assert!(validate_open_url(r"https://github.com\path").is_err());
        assert!(validate_open_url("https://github.com").is_ok());
        assert!(validate_open_url("file:///C:/Windows/System32/cmd.exe").is_err());
    }

    #[test]
    fn rejects_at_sign_hidden_in_fragment_or_query() {
        // A hand-rolled userinfo split would read the trailing `@github.com` as
        // the host and let the real host (`evil.com`) through.
        assert!(validate_open_url("https://evil.com#@github.com").is_err());
        assert!(validate_open_url("https://evil.com?x=@github.com").is_err());
    }

    #[test]
    fn accepts_userinfo_and_explicit_port() {
        assert!(validate_open_url("https://user@github.com").is_ok());
        assert!(validate_open_url("https://github.com:443/path").is_ok());
    }

    #[test]
    fn accepts_mixed_case_host() {
        // The url crate lowercases special-scheme hosts before the compare.
        assert!(validate_open_url("https://GitHub.com").is_ok());
    }

    #[test]
    fn returns_canonicalized_url() {
        // The value opened is the value validated, so it is the canonical form.
        assert_eq!(
            validate_open_url("https://GitHub.com:443/path").unwrap(),
            "https://github.com/path"
        );
    }

    /// Create a unique scratch dir with one file inside; returns the
    /// canonicalized file path and the clean file path as a string.
    fn scratch_dir_with_file(test_name: &str) -> (PathBuf, String) {
        let dir = std::env::temp_dir().join(format!("voxitype-misc-{test_name}"));
        std::fs::create_dir_all(&dir).expect("scratch dir creation failed");
        let file = dir.join("tool.exe");
        std::fs::write(&file, b"stub").expect("stub file write failed");
        let canonical_file = file.canonicalize().expect("canonicalize file failed");
        let clean = canonical_to_clean_string(&canonical_file);
        (canonical_file, clean)
    }

    #[test]
    fn picker_helpers_are_platform_dispatchable() {
        // Compile-time contract: the picker entry points take an AppHandle on
        // every platform, so call sites do not need per-OS branching. The
        // function-pointer coercion proves the signature without opening a
        // dialog (which needs a real display).
        let _dir: fn(
            &tauri::AppHandle<tauri::Wry>,
            &str,
        ) -> std::result::Result<Option<String>, AppError> = pick_directory_blocking::<tauri::Wry>;
        let _files: fn(
            &tauri::AppHandle<tauri::Wry>,
            &str,
            bool,
        ) -> std::result::Result<Vec<String>, AppError> = pick_setup_file_blocking::<tauri::Wry>;
    }

    #[test]
    fn picker_gated_path_accepts_dialog_result() {
        let (canonical_file, file) = scratch_dir_with_file("accept");
        assert!(path_matches_picker_path(Some(&canonical_file), &file));
    }

    #[test]
    fn picker_gated_path_rejects_traversal_and_siblings() {
        let (canonical_file, _file) = scratch_dir_with_file("traversal");
        let dir = canonical_file.parent().unwrap();

        // Sibling file in the same directory.
        let sibling_file = dir.join("sibling.exe");
        std::fs::write(&sibling_file, b"stub").ok();
        if let Ok(sibling) = sibling_file.canonicalize() {
            assert!(!path_matches_picker_path(
                Some(&canonical_file),
                &sibling.to_string_lossy()
            ));
        }

        // Sibling directory with an existing file.
        let sibling = dir
            .parent()
            .map(|p| p.join("voxitype-misc-sibling"))
            .unwrap_or_else(|| std::env::temp_dir().join("voxitype-misc-sibling"));
        std::fs::create_dir_all(&sibling).ok();
        let sibling_file = sibling.join("evil.exe");
        std::fs::write(&sibling_file, b"stub").ok();
        if let Ok(evil) = sibling_file.canonicalize() {
            assert!(!path_matches_picker_path(
                Some(&canonical_file),
                &evil.to_string_lossy()
            ));
        }
        // Traversal that resolves outside the selected file.
        let escaped = dir.join("..").join("voxitype-misc-accept").join("tool.exe");
        assert!(!path_matches_picker_path(
            Some(&canonical_file),
            &escaped.to_string_lossy()
        ));
    }

    #[test]
    fn picker_gated_path_requires_prior_pick() {
        let (_canonical_file, file) = scratch_dir_with_file("no-base");
        assert!(!path_matches_picker_path(None, &file));
    }

    #[test]
    fn picker_gated_path_rejects_missing_file() {
        let (canonical_file, _file) = scratch_dir_with_file("missing-file");
        let ghost = canonical_file.parent().unwrap().join("does-not-exist.exe");
        assert!(!path_matches_picker_path(
            Some(&canonical_file),
            &ghost.to_string_lossy()
        ));
    }

    #[test]
    fn gated_kind_accepts_every_file_of_a_multi_pick_only() {
        let state = test_app_state([2u8; 32]);
        let (first, first_clean) = scratch_dir_with_file("multi-a");
        let (second, second_clean) = scratch_dir_with_file("multi-b");
        let (_other, other_clean) = scratch_dir_with_file("multi-c");
        remember_picker_paths(&state, PICKER_KIND_AUDIO_FILE, vec![first, second]);

        assert!(ensure_picker_backed_path(&state, PICKER_KIND_AUDIO_FILE, &first_clean).is_ok());
        assert!(ensure_picker_backed_path(&state, PICKER_KIND_AUDIO_FILE, &second_clean).is_ok());
        assert!(ensure_picker_backed_path(&state, PICKER_KIND_AUDIO_FILE, &other_clean).is_err());
        assert!(ensure_picker_backed_path(&state, PICKER_KIND_MODEL, &first_clean).is_err());
    }

    fn test_app_state(master_key: [u8; 32]) -> AppStateInner {
        AppStateInner {
            db: crate::storage::Database::open_in_memory().unwrap(),
            pipeline: crate::pipeline::PipelineOrchestrator::new(),
            app_data_dir: PathBuf::from("/test"),
            default_app_data_dir: PathBuf::from("/test"),
            master_key,
            _log_guard: None,
            stt_engine: std::sync::Mutex::new(None),
            last_picker_dirs: std::sync::Mutex::new(std::collections::HashMap::new()),
            authorized_drop_paths: std::sync::Mutex::new(Vec::new()),
            widget_timer: crate::overlay::WidgetTimerState::new(),
            mic_meter: crate::audio::MicMeterState::new(),
            whisper_server: std::sync::Arc::new(crate::stt::WhisperServerManager::new()),
            offline_downloads: crate::offline::OfflineDownloadState::new(),
        }
    }

    #[test]
    fn store_whisper_paths_writes_matching_token() {
        let state = test_app_state([7u8; 32]);
        let (_canonical, binary) = scratch_dir_with_file("store-token");
        let model = binary.clone();

        store_whisper_paths(&state, Some(binary.clone()), Some(model)).unwrap();

        let stored = SettingsManager::new(&state.db)
            .get::<String>(super::super::runtime::WHISPER_BINARY_TOKEN_KEY)
            .unwrap()
            .expect("token must be written");
        let opened = crate::crypto::open_token(&stored, &state.master_key).unwrap();
        assert_eq!(
            opened, binary,
            "token must vouch for the stored binary path"
        );
    }

    #[test]
    fn store_whisper_paths_without_binary_leaves_token_untouched() {
        let state = test_app_state([8u8; 32]);
        let (_canonical, binary) = scratch_dir_with_file("store-token-keep");
        store_whisper_paths(&state, Some(binary.clone()), None).unwrap();

        // A later model-only update must not clear the binary's token.
        store_whisper_paths(&state, None, Some("C:\\models\\base.bin".to_string())).unwrap();
        let stored = SettingsManager::new(&state.db)
            .get::<String>(super::super::runtime::WHISPER_BINARY_TOKEN_KEY)
            .unwrap()
            .expect("token must survive a model-only update");
        assert_eq!(
            crate::crypto::open_token(&stored, &state.master_key).unwrap(),
            binary
        );
    }

    #[test]
    fn resolve_test_api_key_uses_explicit_key() {
        let state = test_app_state([1u8; 32]);
        let resolved = resolve_test_api_key(&state, Some("gsk_direct_key".to_string())).unwrap();
        assert_eq!(resolved, "gsk_direct_key");
    }

    #[test]
    fn resolve_test_api_key_falls_back_to_stored_key_when_none_or_empty() {
        let master_key = [5u8; 32];
        let state = test_app_state(master_key);
        let secret = "gsk_stored_secret_key";
        let encrypted = crate::crypto::encrypt_api_key(secret, &master_key).unwrap();
        crate::storage::SettingsManager::new(&state.db)
            .set("groq_api_key", &encrypted)
            .unwrap();

        assert_eq!(resolve_test_api_key(&state, None).unwrap(), secret);
        assert_eq!(
            resolve_test_api_key(&state, Some(String::new())).unwrap(),
            secret
        );
        assert_eq!(
            resolve_test_api_key(&state, Some("   ".to_string())).unwrap(),
            secret
        );
    }

    #[test]
    fn resolve_test_api_key_fails_when_stored_key_not_set() {
        let state = test_app_state([1u8; 32]);
        let err_none = resolve_test_api_key(&state, None).unwrap_err();
        assert_eq!(err_none.code, crate::error::ErrorCode::SttApiKeyInvalid);
        assert_eq!(err_none.message, "Groq API key is not set");

        let err_empty = resolve_test_api_key(&state, Some(String::new())).unwrap_err();
        assert_eq!(err_empty.code, crate::error::ErrorCode::SttApiKeyInvalid);
        assert_eq!(err_empty.message, "Groq API key is not set");
    }

    #[test]
    fn resolve_test_api_key_fails_when_stored_key_undecryptable_without_leak() {
        let original_key = [3u8; 32];
        let state = test_app_state([4u8; 32]);
        let secret = "gsk_secret_should_never_leak";
        let encrypted = crate::crypto::encrypt_api_key(secret, &original_key).unwrap();
        crate::storage::SettingsManager::new(&state.db)
            .set("groq_api_key", &encrypted)
            .unwrap();

        let err = resolve_test_api_key(&state, None).unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::SttApiKeyInvalid);
        assert_ne!(err.message, "Groq API key is not set");
        assert!(err.message.contains("decrypt") || err.message.contains("master key"));
        assert!(!err.message.contains(secret));
    }

    #[test]
    fn append_picker_paths_merges_folders_dedups_and_enforces_limit() {
        let state = test_app_state([9u8; 32]);
        let (first, first_clean) = scratch_dir_with_file("append-a");
        let (second, second_clean) = scratch_dir_with_file("append-b");

        let added1 = append_picker_paths(
            &state,
            PICKER_KIND_AUDIO_FILE,
            vec![first.clone(), first.clone()],
            20,
        )
        .unwrap();
        assert_eq!(added1, vec![first_clean.clone()]);

        let added2 = append_picker_paths(
            &state,
            PICKER_KIND_AUDIO_FILE,
            vec![first.clone(), second.clone()],
            20,
        )
        .unwrap();
        assert_eq!(added2, vec![second_clean.clone()]);
        assert!(ensure_picker_backed_path(&state, PICKER_KIND_AUDIO_FILE, &first_clean).is_ok());
        assert!(ensure_picker_backed_path(&state, PICKER_KIND_AUDIO_FILE, &second_clean).is_ok());

        // Limit enforcement: cap=2 already reached; adding a new path fails.
        let (third, third_clean) = scratch_dir_with_file("append-c");
        let err = append_picker_paths(&state, PICKER_KIND_AUDIO_FILE, vec![third], 2).unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::InvalidInput);
        assert!(ensure_picker_backed_path(&state, PICKER_KIND_AUDIO_FILE, &third_clean).is_err());
    }

    #[test]
    fn remove_and_clear_picker_paths_update_whitelist() {
        let state = test_app_state([10u8; 32]);
        let (first, first_clean) = scratch_dir_with_file("rem-a");
        let (second, second_clean) = scratch_dir_with_file("rem-b");
        append_picker_paths(&state, PICKER_KIND_AUDIO_FILE, vec![first, second], 20).unwrap();

        remove_picker_path(&state, PICKER_KIND_AUDIO_FILE, &first_clean);
        assert!(ensure_picker_backed_path(&state, PICKER_KIND_AUDIO_FILE, &first_clean).is_err());
        assert!(ensure_picker_backed_path(&state, PICKER_KIND_AUDIO_FILE, &second_clean).is_ok());

        clear_picker_paths(&state, PICKER_KIND_AUDIO_FILE);
        assert!(ensure_picker_backed_path(&state, PICKER_KIND_AUDIO_FILE, &second_clean).is_err());
    }
}
