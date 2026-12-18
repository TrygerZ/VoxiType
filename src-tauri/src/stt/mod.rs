//! Speech-to-text engines — Groq Whisper REST.

pub mod factory;
pub mod groq_stt;
pub mod types;
pub mod whisper_cpp;

pub use factory::SttFactory;
pub use types::{
    DeepgramSttConfig, ElevenLabsSttConfig, GroqSttConfig, OpenAiSttConfig, SttConfig,
    SttEngineKind, TranscriptionResult, WhisperCppConfig,
};

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;

use crate::error::{AppError, Result};

#[cfg(test)]
mod whisper_cancel_tests;

const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(50);

async fn wait_for_cancel(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Relaxed) {
        tokio::time::sleep(CANCEL_POLL_INTERVAL).await;
    }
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
