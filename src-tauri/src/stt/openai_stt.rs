//! OpenAI Audio and Custom OpenAI-compatible speech-to-text adapter.

use async_trait::async_trait;
use serde::Deserialize;

use super::groq_stt::{build_segment, encode_wav_16k_mono, normalize_language};
use super::types::{OpenAiSttConfig, SttConfig, TranscriptSegment, TranscriptionResult};
use super::{
    duration_ms_from_secs, explicit_language, non_empty_or, read_stt_response, wav_multipart_part,
    SttEngine, CLOUD_STT_MAX_RETRIES, CLOUD_STT_RETRY_BASE_DELAY, CLOUD_STT_UPLOAD_TIMEOUT,
};
use crate::error::{AppError, Result};
use crate::util::{
    api_http_client, retry_with_backoff_in_context, validate_api_base_url, RetryContext,
};

pub const DEFAULT_OPENAI_STT_BASE_URL: &str = "https://api.openai.com/v1";
const DEFAULT_OPENAI_STT_MODEL: &str = "gpt-4o-mini-transcribe";

pub struct OpenAiSttEngine {
    client: reqwest::Client,
    config: OpenAiSttConfig,
}

#[derive(Debug, Deserialize)]
struct OpenAiSegment {
    #[serde(default)]
    start: Option<f64>,
    #[serde(default)]
    end: Option<f64>,
    #[serde(default)]
    text: String,
}

#[derive(Debug, Deserialize)]
struct OpenAiSttResponse {
    text: String,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    segments: Vec<OpenAiSegment>,
}

fn parse_openai_segments(segments: &[OpenAiSegment]) -> Vec<TranscriptSegment> {
    segments
        .iter()
        .filter_map(|seg| build_segment(seg.start, seg.end, &seg.text, None))
        .collect()
}

fn provider_label(is_custom: bool) -> &'static str {
    if is_custom {
        "Custom OpenAI"
    } else {
        "OpenAI"
    }
}

fn response_format_for_model(model: &str) -> &'static str {
    let lower = model.to_ascii_lowercase();
    if lower.contains("gpt-4o") && lower.contains("transcribe") {
        "json"
    } else {
        "verbose_json"
    }
}

impl OpenAiSttEngine {
    pub fn new(mut config: OpenAiSttConfig) -> Result<Self> {
        config.base_url = validate_api_base_url(&config.base_url)?;
        let client = api_http_client()?;
        Ok(Self { client, config })
    }

    pub async fn test_connection(api_key: &str, base_url: &str, is_custom: bool) -> Result<()> {
        let validated = validate_api_base_url(base_url)?;
        let key = api_key.trim();
        if !is_custom && key.is_empty() {
            return Err(AppError::api_key_missing("OpenAI API key is not set"));
        }

        let url = format!("{validated}/models");
        let mut req = api_http_client()?.get(&url);
        if !key.is_empty() {
            req = req.bearer_auth(key);
        }
        let resp = req.send().await?;
        read_stt_response(resp, provider_label(is_custom)).await?;
        Ok(())
    }

    fn build_form(&self, wav: Vec<u8>, config: &SttConfig) -> Result<reqwest::multipart::Form> {
        let model = non_empty_or(&self.config.model, DEFAULT_OPENAI_STT_MODEL);
        let mut form = reqwest::multipart::Form::new()
            .part("file", wav_multipart_part(wav)?)
            .text("model", model.to_string())
            .text("temperature", config.temperature.to_string())
            .text("response_format", response_format_for_model(model));

        if let Some(prompt) = config
            .initial_prompt
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            form = form.text("prompt", prompt.to_string());
        }
        if let Some(lang) = explicit_language(&config.language) {
            form = form.text("language", lang.to_string());
        }
        Ok(form)
    }

    async fn send_once(&self, wav: Vec<u8>, config: &SttConfig, api_key: &str) -> Result<String> {
        let form = self.build_form(wav, config)?;
        let url = format!("{}/audio/transcriptions", self.config.base_url);
        let mut req = self
            .client
            .post(&url)
            .multipart(form)
            .timeout(CLOUD_STT_UPLOAD_TIMEOUT);
        if !api_key.is_empty() {
            req = req.bearer_auth(api_key);
        }
        let resp = req.send().await?;
        read_stt_response(resp, provider_label(self.config.is_custom)).await
    }

    fn parse_response(
        body: &str,
        config: &SttConfig,
        sample_count: usize,
    ) -> Result<TranscriptionResult> {
        let parsed: OpenAiSttResponse = serde_json::from_str(body)?;
        let lang_raw = parsed
            .language
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| explicit_language(&config.language));

        Ok(TranscriptionResult {
            text: parsed.text.trim().to_string(),
            confidence: None,
            language: normalize_language(lang_raw),
            duration_ms: duration_ms_from_secs(parsed.duration, sample_count),
            segments: parse_openai_segments(&parsed.segments),
        })
    }
}

#[async_trait]
impl SttEngine for OpenAiSttEngine {
    async fn transcribe(&self, audio: &[f32], config: &SttConfig) -> Result<TranscriptionResult> {
        let api_key = self.config.api_key.trim();
        if !self.config.is_custom && api_key.is_empty() {
            return Err(AppError::api_key_missing("OpenAI API key is not set"));
        }

        let wav = encode_wav_16k_mono(audio);
        let body = retry_with_backoff_in_context(
            CLOUD_STT_MAX_RETRIES,
            CLOUD_STT_RETRY_BASE_DELAY,
            RetryContext::AudioUpload,
            || {
                let wav = wav.clone();
                async move { self.send_once(wav, config, api_key).await }
            },
        )
        .await?;

        Self::parse_response(&body, config, audio.len())
    }

    fn name(&self) -> &'static str {
        if self.config.is_custom {
            "custom_openai_stt"
        } else {
            "openai_audio"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorCode;

    #[test]
    fn response_format_guard_matches_gpt4o_transcribe_models() {
        assert_eq!(response_format_for_model("gpt-4o-transcribe"), "json");
        assert_eq!(response_format_for_model("GPT-4O-Mini-Transcribe"), "json");
        assert_eq!(response_format_for_model("whisper-1"), "verbose_json");
        assert_eq!(
            response_format_for_model("whisper-large-v3"),
            "verbose_json"
        );
    }

    #[tokio::test]
    async fn non_custom_openai_rejects_empty_api_key() {
        let engine = OpenAiSttEngine::new(OpenAiSttConfig::default()).unwrap();
        let err = engine
            .transcribe(&[0.0; 1600], &SttConfig::default())
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::SttApiKeyInvalid);

        let conn_err = OpenAiSttEngine::test_connection("", DEFAULT_OPENAI_STT_BASE_URL, false)
            .await
            .unwrap_err();
        assert_eq!(conn_err.code, ErrorCode::SttApiKeyInvalid);
    }
}
