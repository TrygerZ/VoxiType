//! LLM-based text formatting.
//!
//! - [`rule_based::RuleBasedFormatter`] - regex fallback, always available.
//! - [`openai_compat::OpenAiCompatibleLlm`] - unified OpenAI-compatible HTTP client.
//! - [`anthropic::AnthropicLlm`] - Anthropic Messages API client.
//! - [`ollama::OllamaFormatter`] - legacy local Ollama HTTP (removed in U2.5).
//! - [`groq_llm::GroqLlmFormatter`] - legacy Groq cloud HTTP (removed in U2.5).

pub mod anthropic;
pub mod factory;
pub mod fallback;
pub mod groq_llm;
pub mod ollama;
pub mod openai_compat;
pub mod prompts;
pub mod rule_based;
pub mod types;

#[cfg(test)]
mod groq_llm_tests;

pub use factory::LlmFactory;
pub use fallback::FallbackFormatter;
pub use types::{
    AnthropicLlmConfig, GroqLlmConfig, LlmEngineKind, LlmMode, OllamaConfig, OpenAiCompatLlmConfig,
    RuleBasedConfig,
};

use std::time::Duration;

use async_trait::async_trait;

use crate::error::{AppError, Result};
use crate::util::{
    read_body_capped, retry_after_secs, sanitize_error_body, MAX_RESPONSE_BODY_BYTES,
};

pub(crate) const LLM_MAX_RETRIES: u32 = 3;
pub(crate) const LLM_RETRY_BASE_DELAY: Duration = Duration::from_secs(1);
pub(crate) const TEST_CONNECTION_MAX_TOKENS: u32 = 8;
pub(crate) const TEST_CONNECTION_PROMPT: &str = "Reply with OK";

const TOKENS_PER_WORD: u32 = 3;
const TOKENS_MARGIN: u32 = 200;
const MAX_COMPLETION_TOKENS: u32 = 8192;

pub(crate) fn effective_max_tokens(text: &str, configured: u32) -> u32 {
    let words = text.split_whitespace().count() as u32;
    let scaled = words
        .saturating_mul(TOKENS_PER_WORD)
        .saturating_add(TOKENS_MARGIN);
    scaled.clamp(configured.min(MAX_COMPLETION_TOKENS), MAX_COMPLETION_TOKENS)
}

pub(crate) fn map_llm_transport_error(err: reqwest::Error, provider: &str) -> AppError {
    if err.is_connect() {
        AppError::llm_connection_refused(format!("Failed to connect to {provider}: {err}"))
    } else if err.is_timeout() {
        AppError::timeout(format!("{provider} request timed out: {err}"))
    } else {
        AppError::network(format!("{provider} network error: {err}"))
    }
}

pub(crate) async fn read_llm_response(resp: reqwest::Response, provider: &str) -> Result<String> {
    let status = resp.status();
    // Capture Retry-After before consuming the response body.
    let retry_after = retry_after_secs(resp.headers());
    let body = read_body_capped(resp, MAX_RESPONSE_BODY_BYTES).await?;

    if matches!(
        status,
        reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN
    ) {
        return Err(AppError::llm_api_key_missing(format!(
            "{provider} rejected the API key ({})",
            status.as_u16()
        )));
    }
    if !status.is_success() {
        let safe_body = sanitize_error_body(&body);
        let mut err = AppError::llm(format!("{provider} LLM error {status}: {safe_body}"))
            .with_http_status(status.as_u16());
        if let Some(secs) = retry_after {
            err = err.with_retry_after_secs(secs);
        }
        return Err(err);
    }
    Ok(body)
}

pub(crate) fn normalize_model_ids(ids: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = ids
        .into_iter()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Formats raw transcribed text according to a [`LlmMode`].
#[async_trait]
pub trait LlmFormatter: Send + Sync {
    async fn format(&self, text: &str, mode: &LlmMode, language: &str) -> Result<String>;
    /// Translate text between languages (used by translation mode).
    async fn translate(&self, text: &str, source: &str, target: &str) -> Result<String>;
    /// Name of the engine that produced the last completed `format`/`translate`
    /// output. A wrapper such as [`FallbackFormatter`] reports whichever engine
    /// actually won, so history and telemetry are not misattributed. Before any
    /// call it reports the default (primary) engine.
    fn name(&self) -> &'static str;
    /// Whether this engine can actually translate. Engines that ignore the
    /// request (rule-based cleaner, off) return false so the pipeline can warn
    /// the user instead of silently inserting untranslated text.
    fn supports_translation(&self) -> bool {
        true
    }
    /// Whether the last completed `translate` call silently returned the input
    /// unchanged because the winning engine cannot translate. Only `translate`
    /// updates this; `format` leaves it untouched.
    fn last_translate_fell_back(&self) -> bool {
        false
    }
}
