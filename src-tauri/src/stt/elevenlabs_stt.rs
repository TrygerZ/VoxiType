//! ElevenLabs Scribe speech-to-text adapter.

use async_trait::async_trait;
use serde::Deserialize;

use super::groq_stt::{encode_wav_16k_mono, normalize_language, secs_to_ms};
use super::types::{ElevenLabsSttConfig, SttConfig, TranscriptSegment, TranscriptionResult};
use super::{
    clean_hotwords, duration_ms_from_samples, explicit_language, non_empty_or, read_stt_response,
    wav_multipart_part, SttEngine, CLOUD_STT_MAX_RETRIES, CLOUD_STT_RETRY_BASE_DELAY,
    CLOUD_STT_UPLOAD_TIMEOUT,
};
use crate::error::{AppError, Result};
use crate::util::{
    api_http_client, retry_with_backoff_in_context, validate_api_base_url, RetryContext,
};

pub const DEFAULT_ELEVENLABS_BASE_URL: &str = "https://api.elevenlabs.io";
const DEFAULT_ELEVENLABS_MODEL: &str = "scribe_v2";
const ELEVENLABS_API_KEY_HEADER: &str = "xi-api-key";
const SEGMENT_PAUSE_GAP_MS: u64 = 1200;
const MAX_SEGMENT_WORDS: usize = 25;

pub struct ElevenLabsSttEngine {
    client: reqwest::Client,
    config: ElevenLabsSttConfig,
    base_url: String,
}

#[derive(Debug, Deserialize)]
struct ElevenLabsWord {
    #[serde(default)]
    text: String,
    #[serde(default)]
    start: Option<f64>,
    #[serde(default)]
    end: Option<f64>,
    #[serde(default, rename = "type")]
    word_type: Option<String>,
    #[serde(default)]
    speaker_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ElevenLabsResponse {
    text: String,
    #[serde(default)]
    language_code: Option<String>,
    #[serde(default)]
    language_probability: Option<f32>,
    #[serde(default)]
    words: Vec<ElevenLabsWord>,
}

struct SegmentAccumulator {
    start_ms: u64,
    end_ms: u64,
    words: Vec<String>,
    speaker: Option<String>,
}

impl SegmentAccumulator {
    fn from_word(start_ms: u64, end_ms: u64, text: String, speaker: Option<String>) -> Self {
        Self {
            start_ms,
            end_ms: end_ms.max(start_ms),
            words: vec![text],
            speaker,
        }
    }

    fn push(&mut self, end_ms: u64, text: String) {
        self.end_ms = self.end_ms.max(end_ms);
        self.words.push(text);
    }

    fn into_segment(self) -> TranscriptSegment {
        TranscriptSegment {
            start_ms: self.start_ms,
            end_ms: self.end_ms.max(self.start_ms),
            text: self.words.join(" "),
            raw_text: None,
            speaker: self.speaker,
        }
    }
}

fn should_skip_word(word: &ElevenLabsWord) -> bool {
    matches!(word.word_type.as_deref(), Some("audio_event" | "spacing"))
        || word.text.trim().is_empty()
}

fn normalize_speaker(speaker_id: Option<&str>) -> Option<String> {
    speaker_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn flush_segment(current: &mut Option<SegmentAccumulator>, out: &mut Vec<TranscriptSegment>) {
    if let Some(finished) = current.take() {
        out.push(finished.into_segment());
    }
}

fn push_grouped_word(
    word: &ElevenLabsWord,
    current: &mut Option<SegmentAccumulator>,
    segments: &mut Vec<TranscriptSegment>,
) {
    if should_skip_word(word) {
        return;
    }
    let (Some(start_ms), Some(end_ms)) = (secs_to_ms(word.start), secs_to_ms(word.end)) else {
        return;
    };
    let end_ms = end_ms.max(start_ms);
    let token = word.text.trim().to_string();
    let speaker = normalize_speaker(word.speaker_id.as_deref());

    let split_before = current.as_ref().is_some_and(|acc| {
        start_ms.saturating_sub(acc.end_ms) >= SEGMENT_PAUSE_GAP_MS || acc.speaker != speaker
    });
    if split_before {
        flush_segment(current, segments);
    }

    let ends_sentence = token.ends_with(['.', '?', '!']);
    let acc = match current.as_mut() {
        Some(existing) => {
            existing.push(end_ms, token);
            existing
        }
        None => current.insert(SegmentAccumulator::from_word(
            start_ms, end_ms, token, speaker,
        )),
    };

    if ends_sentence || acc.words.len() >= MAX_SEGMENT_WORDS {
        flush_segment(current, segments);
    }
}

fn group_words_into_segments(words: &[ElevenLabsWord]) -> Vec<TranscriptSegment> {
    let mut segments = Vec::new();
    let mut current: Option<SegmentAccumulator> = None;

    for word in words {
        push_grouped_word(word, &mut current, &mut segments);
    }
    flush_segment(&mut current, &mut segments);
    segments
}

impl ElevenLabsSttEngine {
    pub fn new(config: ElevenLabsSttConfig) -> Result<Self> {
        Self::with_base_url(config, DEFAULT_ELEVENLABS_BASE_URL.to_string())
    }

    pub fn with_base_url(config: ElevenLabsSttConfig, base_url: String) -> Result<Self> {
        let base_url = validate_api_base_url(&base_url)?;
        let client = api_http_client()?;
        Ok(Self {
            client,
            config,
            base_url,
        })
    }

    pub async fn test_connection(api_key: &str, base_url: Option<&str>) -> Result<()> {
        let validated = validate_api_base_url(base_url.unwrap_or(DEFAULT_ELEVENLABS_BASE_URL))?;
        let key = api_key.trim();
        if key.is_empty() {
            return Err(AppError::api_key_missing("ElevenLabs API key is not set"));
        }

        let url = format!("{validated}/v1/user");
        let resp = api_http_client()?
            .get(&url)
            .header(ELEVENLABS_API_KEY_HEADER, key)
            .send()
            .await?;
        read_stt_response(resp, "ElevenLabs").await?;
        Ok(())
    }

    fn build_form(&self, wav: Vec<u8>, config: &SttConfig) -> Result<reqwest::multipart::Form> {
        let model_id = non_empty_or(&self.config.model, DEFAULT_ELEVENLABS_MODEL);
        let granularity = if config.include_timestamps {
            "word"
        } else {
            "none"
        };
        let mut form = reqwest::multipart::Form::new()
            .part("file", wav_multipart_part(wav)?)
            .text("model_id", model_id.to_string())
            .text("timestamps_granularity", granularity)
            .text("tag_audio_events", "false");

        if let Some(lang) = explicit_language(&config.language) {
            form = form.text("language_code", lang.to_string());
        }
        for term in clean_hotwords(&config.hotwords) {
            form = form.text("keyterms", term.to_string());
        }
        Ok(form)
    }

    async fn send_once(&self, wav: Vec<u8>, config: &SttConfig, api_key: &str) -> Result<String> {
        let form = self.build_form(wav, config)?;
        let url = format!("{}/v1/speech-to-text", self.base_url);
        let resp = self
            .client
            .post(&url)
            .header(ELEVENLABS_API_KEY_HEADER, api_key)
            .multipart(form)
            .timeout(CLOUD_STT_UPLOAD_TIMEOUT)
            .send()
            .await?;
        read_stt_response(resp, "ElevenLabs").await
    }

    fn parse_response(
        body: &str,
        config: &SttConfig,
        sample_count: usize,
    ) -> Result<TranscriptionResult> {
        let parsed: ElevenLabsResponse = serde_json::from_str(body)?;
        let lang_raw = parsed
            .language_code
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| explicit_language(&config.language));

        Ok(TranscriptionResult {
            text: parsed.text.trim().to_string(),
            confidence: parsed.language_probability.map(|p| p.clamp(0.0, 1.0)),
            language: normalize_language(lang_raw),
            duration_ms: duration_ms_from_samples(sample_count),
            segments: group_words_into_segments(&parsed.words),
        })
    }
}

#[async_trait]
impl SttEngine for ElevenLabsSttEngine {
    async fn transcribe(&self, audio: &[f32], config: &SttConfig) -> Result<TranscriptionResult> {
        let api_key = self.config.api_key.trim();
        if api_key.is_empty() {
            return Err(AppError::api_key_missing("ElevenLabs API key is not set"));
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
        "elevenlabs_scribe"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorCode;

    #[tokio::test]
    async fn transcribe_rejects_empty_api_key() {
        let engine = ElevenLabsSttEngine::new(ElevenLabsSttConfig::default()).unwrap();
        let err = engine
            .transcribe(&[0.0; 1600], &SttConfig::default())
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::SttApiKeyInvalid);
    }

    #[tokio::test]
    async fn test_connection_rejects_empty_key_and_bad_url() {
        let key_err = ElevenLabsSttEngine::test_connection("   ", None)
            .await
            .unwrap_err();
        assert_eq!(key_err.code, ErrorCode::SttApiKeyInvalid);

        let url_err = ElevenLabsSttEngine::test_connection("xi-key", Some("http://example.com"))
            .await
            .unwrap_err();
        assert_eq!(url_err.code, ErrorCode::InvalidInput);
    }
}
