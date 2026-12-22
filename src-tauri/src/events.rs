//! Typed event emitters (backend -> frontend).

use serde::Serialize;
use tauri::{AppHandle, Emitter, Runtime};

use crate::pipeline::AppStateTag;

#[derive(Debug, Clone, Serialize)]
pub struct StateChanged {
    pub state: AppStateTag,
}

#[derive(Debug, Clone, Serialize)]
pub struct TranscriptionComplete {
    pub id: String,
    pub text: String,
    pub word_count: u32,
    pub duration_ms: i64,
    /// Whether the text actually reached the focused application. False means
    /// the entry exists only in History.
    pub injected: bool,
    /// Process name of the injection target, when known.
    pub app_context: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TranscriptionError {
    pub message: String,
    pub code: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AudioLevel {
    pub level: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct WidgetHideRequested {
    pub id: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct WidgetRevealRequested {
    pub id: u64,
}

/// A user-visible informational notice. `code` lets the frontend map to a
/// translated string; `message` is a plain fallback for unknown codes.
#[derive(Debug, Clone, Serialize)]
pub struct Notice {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ThemeChanged {
    pub theme: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LanguageChanged {
    pub language: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OfflineDownloadProgress {
    pub item_id: String,
    pub kind: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_bps: u64,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub fn emit_file_transcription_progress<R: Runtime>(
    app: &AppHandle<R>,
    progress: crate::pipeline::file_job::Progress,
) {
    if let Err(e) = app.emit("file_transcription_progress", progress) {
        tracing::warn!("Failed to emit file_transcription_progress: {e}");
    }
}

/// Emit a state change event.
pub fn emit_state<R: Runtime>(app: &AppHandle<R>, state: AppStateTag) {
    if let Err(e) = app.emit("state_changed", StateChanged { state }) {
        tracing::warn!("Failed to emit state_changed: {e}");
    }
}

pub fn emit_transcription_complete<R: Runtime>(
    app: &AppHandle<R>,
    id: &str,
    text: &str,
    word_count: u32,
    duration_ms: i64,
    injected: bool,
    app_context: Option<&str>,
) {
    if let Err(e) = app.emit(
        "transcription_complete",
        TranscriptionComplete {
            id: id.to_string(),
            text: text.to_string(),
            word_count,
            duration_ms,
            injected,
            app_context: app_context.map(str::to_string),
        },
    ) {
        tracing::warn!("Failed to emit transcription_complete: {e}");
    }
}

pub fn emit_transcription_error<R: Runtime>(app: &AppHandle<R>, message: &str, code: &str) {
    if let Err(e) = app.emit(
        "transcription_error",
        TranscriptionError {
            message: message.to_string(),
            code: code.to_string(),
        },
    ) {
        tracing::warn!("Failed to emit transcription_error: {e}");
    }
}

pub fn emit_audio_level<R: Runtime>(app: &AppHandle<R>, level: f32) {
    if let Err(e) = app.emit("audio_level", AudioLevel { level }) {
        tracing::warn!("Failed to emit audio_level: {e}");
    }
}

pub fn emit_widget_hide_requested<R: Runtime>(app: &AppHandle<R>, id: u64) {
    if let Err(e) = app.emit("floating_widget_hide_requested", WidgetHideRequested { id }) {
        tracing::warn!("Failed to emit floating_widget_hide_requested: {e}");
    }
}

/// Emit a user-visible notice (non-error informational signal).
pub fn emit_notice<R: Runtime>(app: &AppHandle<R>, code: &str, message: &str) {
    if let Err(e) = app.emit(
        "notice",
        Notice {
            code: code.to_string(),
            message: message.to_string(),
        },
    ) {
        tracing::warn!("Failed to emit notice: {e}");
    }
}

pub fn emit_widget_reveal_requested<R: Runtime>(app: &AppHandle<R>, id: u64) {
    if let Err(e) = app.emit(
        "floating_widget_reveal_requested",
        WidgetRevealRequested { id },
    ) {
        tracing::warn!("Failed to emit floating_widget_reveal_requested: {e}");
    }
}

pub fn emit_theme_changed<R: Runtime>(app: &AppHandle<R>, theme: &str) {
    if let Err(e) = app.emit(
        "theme_changed",
        ThemeChanged {
            theme: theme.to_string(),
        },
    ) {
        tracing::warn!("Failed to emit theme_changed: {e}");
    }
}

pub fn emit_language_changed<R: Runtime>(app: &AppHandle<R>, language: &str) {
    if let Err(e) = app.emit(
        "language_changed",
        LanguageChanged {
            language: language.to_string(),
        },
    ) {
        tracing::warn!("Failed to emit language_changed: {e}");
    }
}

pub fn emit_offline_download_progress<R: Runtime>(
    app: &AppHandle<R>,
    progress: OfflineDownloadProgress,
) {
    if let Err(e) = app.emit("offline_download_progress", progress) {
        tracing::warn!("Failed to emit offline_download_progress: {e}");
    }
}
