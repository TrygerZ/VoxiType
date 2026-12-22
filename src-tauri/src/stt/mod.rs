//! Speech-to-text engines and shared cloud adapter helpers.

pub mod deepgram_stt;
pub mod elevenlabs_stt;
pub mod factory;
pub mod groq_stt;
pub mod openai_stt;
pub mod types;
pub mod whisper_cpp;
pub mod whisper_server;

pub use factory::SttFactory;
pub use types::{
    DeepgramSttConfig, ElevenLabsSttConfig, GroqSttConfig, OpenAiSttConfig, SttConfig,
    SttEngineKind, TranscriptSegment, TranscriptionResult, WhisperCppConfig,
};
pub use whisper_server::{
    OsWhisperServerSpawner, ServerProcess, ServerSpawner, WhisperServerConfig, WhisperServerEngine,
    WhisperServerManager, WhisperServerStatus, DEFAULT_IDLE_UNLOAD_MINUTES,
    DEFAULT_WHISPER_SERVER_THREADS,
};

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;

use crate::error::{AppError, Result};
use crate::util::{
    read_body_capped, retry_after_secs, sanitize_error_body, MAX_RESPONSE_BODY_BYTES,
};

#[cfg(test)]
mod whisper_cancel_tests;

const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(50);

pub(crate) const CLOUD_STT_UPLOAD_TIMEOUT: Duration = Duration::from_secs(120);
pub(crate) const CLOUD_STT_MAX_RETRIES: u32 = 3;
pub(crate) const CLOUD_STT_RETRY_BASE_DELAY: Duration = Duration::from_secs(1);
pub(crate) const STT_SAMPLE_RATE_HZ: u64 = 16_000;
pub(crate) const MAX_CLOUD_HOTWORDS: usize = 100;

async fn wait_for_cancel(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Relaxed) {
        tokio::time::sleep(CANCEL_POLL_INTERVAL).await;
    }
}

pub(crate) fn non_empty_or<'a>(value: &'a str, default: &'a str) -> &'a str {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        default
    } else {
        trimmed
    }
}

pub(crate) fn explicit_language(language: &str) -> Option<&str> {
    let trimmed = language.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
        None
    } else {
        Some(trimmed)
    }
}

pub(crate) fn clean_hotwords(hotwords: &[String]) -> Vec<&str> {
    hotwords
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .take(MAX_CLOUD_HOTWORDS)
        .collect()
}

pub(crate) fn duration_ms_from_samples(sample_count: usize) -> u64 {
    (sample_count as u64).saturating_mul(1000) / STT_SAMPLE_RATE_HZ
}

pub(crate) fn duration_ms_from_secs(secs: Option<f64>, sample_count: usize) -> u64 {
    secs.filter(|d| d.is_finite() && *d >= 0.0)
        .map(|d| (d * 1000.0).round() as u64)
        .unwrap_or_else(|| duration_ms_from_samples(sample_count))
}

pub(crate) fn wav_multipart_part(wav: Vec<u8>) -> Result<reqwest::multipart::Part> {
    reqwest::multipart::Part::bytes(wav)
        .file_name("audio.wav")
        .mime_str("audio/wav")
        .map_err(|e| AppError::stt(format!("multipart error: {e}")))
}

pub(crate) async fn read_stt_response(resp: reqwest::Response, provider: &str) -> Result<String> {
    let status = resp.status();
    // Capture Retry-After before consuming the response body.
    let retry_after = retry_after_secs(resp.headers());
    let body = read_body_capped(resp, MAX_RESPONSE_BODY_BYTES).await?;

    if matches!(
        status,
        reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN
    ) {
        return Err(AppError::api_key_missing(format!(
            "{provider} rejected the API key ({})",
            status.as_u16()
        )));
    }
    if !status.is_success() {
        let safe_body = sanitize_error_body(&body);
        let mut err = AppError::stt_api(format!("{provider} STT error {status}: {safe_body}"))
            .with_http_status(status.as_u16());
        if let Some(secs) = retry_after {
            err = err.with_retry_after_secs(secs);
        }
        return Err(err);
    }
    Ok(body)
}

/// Transcribes 16 kHz mono `f32` audio into text.
#[async_trait]
pub trait SttEngine: Send + Sync {
    async fn transcribe(&self, audio: &[f32], config: &SttConfig) -> Result<TranscriptionResult>;
    /// Override to abort blocking OS child processes immediately on cancel.
    async fn transcribe_cancellable(
        &self,
        audio: &[f32],
        config: &SttConfig,
        cancel: &Arc<AtomicBool>,
    ) -> Result<TranscriptionResult> {
        if cancel.load(Ordering::Relaxed) {
            return Err(AppError::cancelled("Transcription cancelled"));
        }
        tokio::select! {
            result = self.transcribe(audio, config) => result,
            _ = wait_for_cancel(cancel) => Err(AppError::cancelled("Transcription cancelled")),
        }
    }
    /// Human-readable engine name for logging / history.
    fn name(&self) -> &'static str;
}
