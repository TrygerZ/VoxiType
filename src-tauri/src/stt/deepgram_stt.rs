//! Deepgram Nova speech-to-text adapter.

use async_trait::async_trait;
use serde::Deserialize;

use super::groq_stt::{build_segment, encode_wav_16k_mono, normalize_language};
use super::types::{DeepgramSttConfig, SttConfig, TranscriptSegment, TranscriptionResult};
use super::{
    clean_hotwords, duration_ms_from_secs, explicit_language, non_empty_or, read_stt_response,
    SttEngine, CLOUD_STT_MAX_RETRIES, CLOUD_STT_RETRY_BASE_DELAY, CLOUD_STT_UPLOAD_TIMEOUT,
};
use crate::error::{AppError, Result};
use crate::util::{
    api_http_client, retry_with_backoff_in_context, validate_api_base_url, RetryContext,
};

pub const DEFAULT_DEEPGRAM_BASE_URL: &str = "https://api.deepgram.com";
const DEFAULT_DEEPGRAM_MODEL: &str = "nova-3";
const NOVA_3_MODEL_PREFIX: &str = "nova-3";
const NOVA_2_KEYWORD_WEIGHT: &str = "2";

pub struct DeepgramSttEngine {
    client: reqwest::Client,
    config: DeepgramSttConfig,
    base_url: String,
}

#[derive(Debug, Deserialize)]
struct DeepgramResponse {
    #[serde(default)]
    metadata: Option<DeepgramMetadata>,
    #[serde(default)]
    results: Option<DeepgramResults>,
}

#[derive(Debug, Deserialize)]
struct DeepgramMetadata {
    #[serde(default)]
    duration: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct DeepgramResults {
    #[serde(default)]
    channels: Vec<DeepgramChannel>,
    #[serde(default)]
    utterances: Vec<DeepgramUtterance>,
}

#[derive(Debug, Deserialize)]
struct DeepgramUtterance {
    #[serde(default)]
    start: Option<f64>,
    #[serde(default)]
    end: Option<f64>,
    #[serde(default)]
    transcript: String,
    #[serde(default)]
    speaker: Option<serde_json::Value>,
}

fn format_deepgram_speaker(value: Option<&serde_json::Value>) -> Option<String> {
    match value {
        Some(serde_json::Value::Number(n)) => n
            .as_u64()
            .map(|idx| format!("Speaker {}", idx.saturating_add(1))),
        Some(serde_json::Value::String(s)) => {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
        _ => None,
    }
}

fn parse_utterances(utterances: &[DeepgramUtterance]) -> Vec<TranscriptSegment> {
    utterances
        .iter()
        .filter_map(|u| {
            build_segment(
                u.start,
                u.end,
                &u.transcript,
                format_deepgram_speaker(u.speaker.as_ref()),
            )
        })
        .collect()
}

#[derive(Debug, Deserialize)]
struct DeepgramChannel {
    #[serde(default)]
    detected_language: Option<String>,
    #[serde(default)]
    alternatives: Vec<DeepgramAlternative>,
}

#[derive(Debug, Deserialize)]
struct DeepgramAlternative {
    #[serde(default)]
    transcript: String,
    #[serde(default)]
    confidence: Option<f32>,
    #[serde(default)]
    languages: Vec<String>,
}

impl DeepgramSttEngine {
    pub fn new(config: DeepgramSttConfig) -> Result<Self> {
        Self::with_base_url(config, DEFAULT_DEEPGRAM_BASE_URL.to_string())
    }

    pub fn with_base_url(config: DeepgramSttConfig, base_url: String) -> Result<Self> {
        let base_url = validate_api_base_url(&base_url)?;
        let client = api_http_client()?;
        Ok(Self {
            client,
            config,
            base_url,
        })
    }

    pub async fn test_connection(api_key: &str, base_url: Option<&str>) -> Result<()> {
        let validated = validate_api_base_url(base_url.unwrap_or(DEFAULT_DEEPGRAM_BASE_URL))?;
        let key = api_key.trim();
        if key.is_empty() {
            return Err(AppError::api_key_missing("Deepgram API key is not set"));
        }

        let url = format!("{validated}/v1/projects");
        let resp = api_http_client()?
            .get(&url)
            .header(reqwest::header::AUTHORIZATION, format!("Token {key}"))
            .send()
            .await?;
        read_stt_response(resp, "Deepgram").await?;
        Ok(())
    }

    fn build_listen_url(&self, config: &SttConfig) -> Result<url::Url> {
        let mut url = url::Url::parse(&format!("{}/v1/listen", self.base_url))
            .map_err(|e| AppError::invalid_input(format!("Invalid Deepgram URL: {e}")))?;
        let model = non_empty_or(&self.config.model, DEFAULT_DEEPGRAM_MODEL);
        let is_nova_3 = model.to_ascii_lowercase().starts_with(NOVA_3_MODEL_PREFIX);

        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("model", model);
            pairs.append_pair("smart_format", "true");
            pairs.append_pair("punctuate", "true");
            if config.include_timestamps {
                pairs.append_pair("utterances", "true");
            }
            match explicit_language(&config.language) {
                Some(lang) => {
                    pairs.append_pair("language", lang);
                }
                None => {
                    pairs.append_pair("detect_language", "true");
                }
            }
            for term in clean_hotwords(&config.hotwords) {
                if is_nova_3 {
                    pairs.append_pair("keyterm", term);
                } else {
                    pairs.append_pair("keywords", &format!("{term}:{NOVA_2_KEYWORD_WEIGHT}"));
                }
            }
        }
        Ok(url)
    }

    async fn send_once(&self, url: &url::Url, wav: Vec<u8>, api_key: &str) -> Result<String> {
        let resp = self
            .client
            .post(url.clone())
            .header(reqwest::header::AUTHORIZATION, format!("Token {api_key}"))
            .header(reqwest::header::CONTENT_TYPE, "audio/wav")
            .body(wav)
            .timeout(CLOUD_STT_UPLOAD_TIMEOUT)
            .send()
            .await?;
        read_stt_response(resp, "Deepgram").await
    }

    fn extract_language<'a>(
        channel: Option<&'a DeepgramChannel>,
        alt: Option<&'a DeepgramAlternative>,
        config: &'a SttConfig,
    ) -> Option<&'a str> {
        alt.and_then(|a| {
            a.languages
                .iter()
                .find(|l| !l.trim().is_empty())
                .map(String::as_str)
        })
        .or_else(|| {
            channel.and_then(|c| {
                c.detected_language
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
            })
        })
        .or_else(|| explicit_language(&config.language))
    }

    fn parse_response(
        body: &str,
        config: &SttConfig,
        sample_count: usize,
    ) -> Result<TranscriptionResult> {
        let parsed: DeepgramResponse = serde_json::from_str(body)?;
        let channel = parsed.results.as_ref().and_then(|r| r.channels.first());
        let alt = channel.and_then(|c| c.alternatives.first());

        let text = alt
            .map(|a| a.transcript.trim().to_string())
            .unwrap_or_default();
        let confidence = alt.and_then(|a| a.confidence).map(|c| c.clamp(0.0, 1.0));
        let lang_raw = Self::extract_language(channel, alt, config);
        let duration_ms =
            duration_ms_from_secs(parsed.metadata.and_then(|m| m.duration), sample_count);
        let segments = parsed
            .results
            .as_ref()
            .map(|r| parse_utterances(&r.utterances))
            .unwrap_or_default();

        Ok(TranscriptionResult {
            text,
            confidence,
            language: normalize_language(lang_raw),
            duration_ms,
            segments,
        })
    }
}

#[async_trait]
impl SttEngine for DeepgramSttEngine {
    async fn transcribe(&self, audio: &[f32], config: &SttConfig) -> Result<TranscriptionResult> {
        let api_key = self.config.api_key.trim();
        if api_key.is_empty() {
            return Err(AppError::api_key_missing("Deepgram API key is not set"));
        }

        let url = self.build_listen_url(config)?;
        let wav = encode_wav_16k_mono(audio);
        let body = retry_with_backoff_in_context(
            CLOUD_STT_MAX_RETRIES,
            CLOUD_STT_RETRY_BASE_DELAY,
            RetryContext::AudioUpload,
            || {
                let wav = wav.clone();
                let url = url.clone();
                async move { self.send_once(&url, wav, api_key).await }
            },
        )
        .await?;

        Self::parse_response(&body, config, audio.len())
    }

    fn name(&self) -> &'static str {
        "deepgram_nova"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorCode;

    #[test]
    fn parse_response_prefers_alternative_languages_and_metadata_duration() {
        let body = r#"{
            "metadata": { "duration": 2.25 },
            "results": {
                "channels": [{
                    "detected_language": "en",
                    "alternatives": [{
                        "transcript": "  halo dunia  ",
                        "confidence": 0.91,
                        "languages": ["id"]
                    }]
                }]
            }
        }"#;
        let res = DeepgramSttEngine::parse_response(body, &SttConfig::default(), 16_000).unwrap();
        assert_eq!(res.text, "halo dunia");
        assert_eq!(res.language, "id");
        assert_eq!(res.duration_ms, 2250);
        assert_eq!(res.confidence, Some(0.91));
    }

    #[tokio::test]
    async fn transcribe_rejects_empty_api_key() {
        let engine = DeepgramSttEngine::new(DeepgramSttConfig::default()).unwrap();
        let err = engine
            .transcribe(&[0.0; 1600], &SttConfig::default())
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::SttApiKeyInvalid);
    }
}
