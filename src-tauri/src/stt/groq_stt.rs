//! Groq Whisper REST STT client.
//!
//! POSTs a 16 kHz mono WAV (built in-memory from the captured samples) to
//! `https://api.groq.com/openai/v1/audio/transcriptions` and parses the
//! `verbose_json` response.

use std::time::Duration;

use async_trait::async_trait;
use serde::Deserialize;

use super::types::{GroqSttConfig, TranscriptSegment};
use super::{SttConfig, SttEngine, TranscriptionResult};
use crate::error::{AppError, Result};

const GROQ_STT_URL: &str = "https://api.groq.com/openai/v1/audio/transcriptions";

/// Maximum duration to wait for Groq STT upload and transcription.
/// Kept consistent with `MAX_RECORDING_DURATION_SECS` (300s) so full-length
/// recordings have enough time to upload and transcribe even on slow links.
pub const GROQ_STT_TIMEOUT: Duration = Duration::from_secs(300);

pub struct GroqSttEngine {
    client: reqwest::Client,
    config: GroqSttConfig,
}

impl GroqSttEngine {
    pub fn new(config: GroqSttConfig) -> Result<Self> {
        Ok(Self {
            client: crate::util::api_http_client()?,
            config,
        })
    }

    /// Single-pass transcription: encode audio, call Groq, parse response.
    async fn transcribe_once(
        &self,
        audio: &[f32],
        config: &SttConfig,
    ) -> Result<TranscriptionResult> {
        let wav = encode_wav_16k_mono(audio);
        let language = if config.language == "auto" {
            None
        } else {
            Some(config.language.clone())
        };

        let body = crate::util::retry_with_backoff_in_context(
            3,
            std::time::Duration::from_secs(1),
            crate::util::RetryContext::AudioUpload,
            || {
                let wav = wav.clone();
                let language = language.clone();
                async move {
                    let part = reqwest::multipart::Part::bytes(wav)
                        .file_name("audio.wav")
                        .mime_str("audio/wav")
                        .map_err(|e| AppError::stt(format!("multipart error: {e}")))?;

                    let mut form = reqwest::multipart::Form::new()
                        .part("file", part)
                        .text("model", self.config.model.clone())
                        .text("temperature", config.temperature.to_string())
                        .text("response_format", "verbose_json");

                    if let Some(ref prompt) = config.initial_prompt {
                        form = form.text("prompt", prompt.clone());
                    }

                    if let Some(lang) = language {
                        form = form.text("language", lang);
                    }

                    let resp = self
                        .client
                        .post(GROQ_STT_URL)
                        .bearer_auth(&self.config.api_key)
                        .multipart(form)
                        .timeout(GROQ_STT_TIMEOUT)
                        .send()
                        .await?;

                    let status = resp.status();
                    // Capture the header before the body reader consumes the response.
                    let retry_after = crate::util::retry_after_secs(resp.headers());
                    let body =
                        crate::util::read_body_capped(resp, crate::util::MAX_RESPONSE_BODY_BYTES)
                            .await?;

                    if status == reqwest::StatusCode::UNAUTHORIZED {
                        return Err(AppError::new(
                            crate::error::ErrorCode::SttApiKeyInvalid,
                            "Groq rejected the API key (401)",
                        ));
                    }
                    if !status.is_success() {
                        // The upstream body is untrusted: sanitize and cap it so
                        // oversized or hostile payloads cannot flood logs or the UI.
                        let safe_body = crate::util::sanitize_error_body(&body);
                        let mut err =
                            AppError::stt_api(format!("Groq STT error {status}: {safe_body}"))
                                .with_http_status(status.as_u16());
                        if let Some(secs) = retry_after {
                            err = err.with_retry_after_secs(secs);
                        }
                        return Err(err);
                    }
                    Ok(body)
                }
            },
        )
        .await?;

        parse_groq_response(&body, config)
    }
}

pub(super) fn secs_to_ms(secs: Option<f64>) -> Option<u64> {
    secs.filter(|s| s.is_finite() && *s >= 0.0)
        .map(|s| (s * 1000.0).round() as u64)
}

pub(super) fn build_segment(
    start: Option<f64>,
    end: Option<f64>,
    text: &str,
    speaker: Option<String>,
) -> Option<TranscriptSegment> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let start_ms = secs_to_ms(start)?;
    let end_ms = secs_to_ms(end)?.max(start_ms);
    Some(TranscriptSegment {
        start_ms,
        end_ms,
        text: trimmed.to_string(),
        raw_text: None,
        speaker,
    })
}

fn parse_groq_segments(segments: &[GroqSegment]) -> Vec<TranscriptSegment> {
    segments
        .iter()
        .filter_map(|seg| build_segment(seg.start, seg.end, seg.text.as_deref()?, None))
        .collect()
}

pub(crate) fn parse_groq_response(body: &str, config: &SttConfig) -> Result<TranscriptionResult> {
    let parsed: GroqResponse = serde_json::from_str(body)?;
    let confidence = compute_confidence(&parsed.segments);
    let segments = parse_groq_segments(&parsed.segments);

    let whisper_lang = normalize_language(parsed.language.as_deref());
    let text = parsed.text.trim().to_string();
    let language = resolve_detected_language(&text, &whisper_lang, &config.language);
    Ok(TranscriptionResult {
        text,
        confidence,
        language,
        duration_ms: parsed.duration.map(|d| (d * 1000.0) as u64).unwrap_or(0),
        segments,
    })
}

#[derive(Debug, Deserialize)]
struct GroqSegment {
    #[serde(default)]
    start: Option<f64>,
    #[serde(default)]
    end: Option<f64>,
    #[serde(default)]
    text: Option<String>,
    /// Average log-probability of tokens in this segment (from verbose_json).
    /// Higher (less negative) = more confident transcription. Used as a
    /// language-correctness signal: when Whisper transcribes in the wrong
    /// language, avg_logprob drops significantly.
    #[serde(default)]
    avg_logprob: Option<f32>,
}

#[derive(Debug, Deserialize)]
struct GroqResponse {
    text: String,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    segments: Vec<GroqSegment>,
}

#[async_trait]
impl SttEngine for GroqSttEngine {
    async fn transcribe(&self, audio: &[f32], config: &SttConfig) -> Result<TranscriptionResult> {
        if self.config.api_key.trim().is_empty() {
            return Err(AppError::api_key_missing("Groq API key is not set"));
        }

        let first = self.transcribe_once(audio, config).await?;

        if config.language != "auto" {
            return Ok(first);
        }

        // Whisper's auto-detection can misdetect English as Indonesian,
        // especially for longer clips. When it does, Whisper transcribes the
        // English audio *as* Indonesian text — so the text itself looks
        // Indonesian and simple heuristics can't catch the error.
        //
        // Strategy: when auto-detect says "id", re-transcribe with an explicit
        // "en" hint and compare, but only when first-pass confidence is below the
        // verification threshold. High-confidence Indonesian speech skips this
        // expensive second pass.
        if should_verify_id_transcription(&config.language, &first) {
            let en_config = SttConfig {
                language: "en".to_string(),
                ..config.clone()
            };
            match self.transcribe_once(audio, &en_config).await {
                Ok(en_result) => {
                    let winner = pick_better_transcription(first, en_result);
                    tracing::info!(
                        "STT auto-detect: id→en verification picked '{}'",
                        winner.language
                    );
                    return Ok(winner);
                }
                Err(e) => {
                    tracing::warn!("STT en re-transcription failed, using first pass: {e}");
                }
            }
        }

        Ok(first)
    }

    fn name(&self) -> &'static str {
        "groq_whisper"
    }
}

/// Minimum confidence score to accept auto-detected Indonesian without English verification.
///
/// In `compute_confidence`, segment `avg_logprob` values in `[-2.0, 0.0]` are mapped
/// to `[0.0, 1.0]`. Genuine language transcription typically yields `avg_logprob >= -0.5`
/// (confidence >= 0.75), whereas English audio erroneously forced into Indonesian
/// yields `avg_logprob < -0.6` (confidence < 0.70). The 0.75 threshold avoids a
/// redundant second upload for high-confidence Indonesian speech while preserving
/// fallback verification for doubtful or misdetected clips.
pub const ID_VERIFICATION_CONFIDENCE_THRESHOLD: f32 = 0.75;

/// Decide whether an auto-detected Indonesian result requires an English verification pass.
///
/// An unknown confidence (`None`) must not silently disable verification, so it
/// is treated as "needs checking".
fn should_verify_id_transcription(config_language: &str, first: &TranscriptionResult) -> bool {
    config_language == "auto"
        && first.language == "id"
        && first
            .confidence
            .is_none_or(|c| c < ID_VERIFICATION_CONFIDENCE_THRESHOLD)
}

/// Derive a 0.0–1.0 confidence score from segment avg_logprob values.
///
/// Whisper's `verbose_json` includes `avg_logprob` per segment — the average
/// log-probability of generated tokens. When Whisper transcribes in the
/// *correct* language, tokens match the audio well and avg_logprob is high
/// (e.g. −0.3). When it transcribes in the *wrong* language, it forces
/// tokens that don't match the audio and avg_logprob drops (e.g. −1.2).
///
/// We convert avg_logprob to a 0–1 scale where 0 ≈ −2.0 (very poor) and
/// 1.0 ≈ 0.0 (perfect). This gives `pick_better_transcription` a
/// language-agnostic quality signal that works in both directions.
///
/// Returns `None` when no segment carries `avg_logprob` (empty segments or a
/// provider schema change), so callers treat the confidence as unknown rather
/// than optimistically assuming 1.0. The drift is warned once per process.
fn compute_confidence(segments: &[GroqSegment]) -> Option<f32> {
    let logprobs: Vec<f32> = segments.iter().filter_map(|s| s.avg_logprob).collect();
    if logprobs.is_empty() {
        warn_missing_logprobs_once();
        return None;
    }
    let avg = logprobs.iter().sum::<f32>() / logprobs.len() as f32;
    // Map [−2.0, 0.0] → [0.0, 1.0]
    Some((1.0 + avg / 2.0).clamp(0.0, 1.0))
}

/// Warn once per process that Groq returned no `avg_logprob`, so confidence is
/// unknown. Repeated warnings would flood the log on every transcription.
fn warn_missing_logprobs_once() {
    static WARNED: std::sync::Once = std::sync::Once::new();
    WARNED.call_once(|| {
        tracing::warn!(
            "Groq verbose_json returned no segment avg_logprob; \
             confidence is unknown and language verification will run"
        );
    });
}

/// Compare two transcription results (one auto-detected as "id", one forced
/// "en") and return whichever text is more internally consistent with its
/// own detected language.
///
/// When Whisper misdetects English as Indonesian, the "id" pass produces
/// Indonesian-ish text while the "en" pass produces clear English. When the
/// audio is genuinely Indonesian, the "id" pass produces clear Indonesian
/// while the "en" pass produces English-ish gibberish or mixed text. We pick
/// the result whose text has more function-word markers of its own language.
fn pick_better_transcription(
    id_result: TranscriptionResult,
    en_result: TranscriptionResult,
) -> TranscriptionResult {
    // Primary signal: confidence (derived from avg_logprob).
    // The correct-language pass has measurably higher confidence because
    // Whisper's token probabilities are higher when the language matches.
    // A missing confidence on either side is unknown, so skip the numeric
    // comparison and go straight to the text-marker tie-break.
    const CONFIDENCE_THRESHOLD: f32 = 0.1;
    if let (Some(id_conf), Some(en_conf)) = (id_result.confidence, en_result.confidence) {
        if en_conf > id_conf + CONFIDENCE_THRESHOLD {
            return en_result;
        }
        if id_conf > en_conf + CONFIDENCE_THRESHOLD {
            return id_result;
        }
    }

    // Confidence is too close to call — fall back to text markers.
    let id_lower = format!(" {} ", id_result.text.to_lowercase());

    let id_id_count = ID_LANGUAGE_MARKERS
        .iter()
        .filter(|&&m| id_lower.contains(m))
        .count();
    let id_en_count = EN_LANGUAGE_MARKERS
        .iter()
        .filter(|&&m| id_lower.contains(m))
        .count();

    // Only override auto-detect when the text *contradicts* the detection:
    // the "id" pass produced English markers (and no Indonesian), meaning
    // Whisper transcribed English audio but labeled it Indonesian.
    if id_en_count > 0 && id_id_count == 0 {
        return en_result;
    }
    // Otherwise trust Whisper's auto-detection — both passes produced
    // plausible text and we have no strong reason to override.
    id_result
}

/// Common English function words for language detection.
/// These are language-specific — they don't appear in Indonesian text.
const EN_LANGUAGE_MARKERS: &[&str] = &[
    " the ", " and ", " is ", " to ", " of ", " a ", " in ", " for ", " it ", " with ", " you ",
    " that ", " have ", " this ", " from ", " or ", " be ", " are ", " was ", " will ", " can ",
    " do ", " not ", " on ", " at ", " we ", " he ", " she ", " they ", " but ", " what ",
    " when ", " how ", " why ", " who ", " there ", " been ",
];

/// Common Indonesian function words for language detection.
/// These are language-specific — they don't appear in English text.
const ID_LANGUAGE_MARKERS: &[&str] = &[
    " yang ", " dan ", " di ", " ini ", " itu ", " dari ", " dengan ", " untuk ", " tidak ",
    " adalah ", " juga ", " karena ", " pada ", " saya ", " anda ", " dia ", " kita ", " mereka ",
    " bisa ", " akan ", " sudah ", " atau ", " ya ", " nah ", " lagi ", " belum ", " hanya ",
    " masih ", " sangat ",
];

const WHISPER_LANGUAGE_CODES: &[(&str, &str)] = &[
    ("id", "indonesian"),
    ("en", "english"),
    ("ms", "malay"),
    ("zh", "chinese"),
    ("ja", "japanese"),
    ("ko", "korean"),
    ("es", "spanish"),
    ("fr", "french"),
    ("de", "german"),
    ("pt", "portuguese"),
    ("it", "italian"),
    ("nl", "dutch"),
    ("ru", "russian"),
    ("ar", "arabic"),
    ("hi", "hindi"),
    ("th", "thai"),
    ("vi", "vietnamese"),
    ("tl", "tagalog"),
    ("tr", "turkish"),
    ("pl", "polish"),
    ("uk", "ukrainian"),
    ("sv", "swedish"),
    ("da", "danish"),
    ("no", "norwegian"),
    ("fi", "finnish"),
    ("cs", "czech"),
    ("el", "greek"),
    ("he", "hebrew"),
    ("ro", "romanian"),
    ("hu", "hungarian"),
];

/// Map Whisper's verbose language names to ISO 639-1 codes used internally.
pub(crate) fn normalize_language(lang: Option<&str>) -> String {
    let Some(trimmed) = lang.map(str::trim).filter(|s| !s.is_empty()) else {
        return "unknown".to_string();
    };
    if trimmed.eq_ignore_ascii_case("mandarin") {
        return "zh".to_string();
    }
    if let Some(&(code, _)) = WHISPER_LANGUAGE_CODES.iter().find(|&&(code, name)| {
        trimmed.eq_ignore_ascii_case(code) || trimmed.eq_ignore_ascii_case(name)
    }) {
        return code.to_string();
    }
    trimmed.to_ascii_lowercase()
}

/// Resolve the final detected language, bypassing EN/ID heuristics for non-EN/ID languages.
pub(crate) fn resolve_detected_language(
    text: &str,
    whisper_lang: &str,
    requested_lang: &str,
) -> String {
    let is_explicit_non_en_id = !requested_lang.is_empty()
        && requested_lang != "auto"
        && requested_lang != "en"
        && requested_lang != "id";
    if is_explicit_non_en_id {
        return if whisper_lang == "unknown" {
            requested_lang.to_string()
        } else {
            whisper_lang.to_string()
        };
    }
    if !matches!(whisper_lang, "en" | "id" | "unknown") {
        return whisper_lang.to_string();
    }
    reconcile_language(text, whisper_lang)
}

/// Cross-check Whisper's detected language against the transcribed text.
///
/// These function words are language-specific — "the"/"is"/"of" never
/// appear in Indonesian, "yang"/"dan"/"di" never appear in English — so
/// even a single marker is a strong signal. The text is padded with
/// spaces so the first and last words are matched correctly.
///
/// Returns the corrected language code, or the original when the text
/// is ambiguous (no markers of either language).
fn reconcile_language(text: &str, whisper_lang: &str) -> String {
    if whisper_lang != "id" && whisper_lang != "en" && whisper_lang != "unknown" {
        return whisper_lang.to_string();
    }
    let lower = format!(" {} ", text.to_lowercase());
    let en_count = EN_LANGUAGE_MARKERS
        .iter()
        .filter(|&&m| lower.contains(m))
        .count();
    let id_count = ID_LANGUAGE_MARKERS
        .iter()
        .filter(|&&m| lower.contains(m))
        .count();
    // Function words are language-specific, so a single marker is decisive
    // when the other language has none.
    if en_count >= 1 && id_count == 0 {
        return "en".to_string();
    }
    if id_count >= 1 && en_count == 0 {
        return "id".to_string();
    }
    // When both appear (code-switching), trust the majority.
    if en_count > id_count {
        return "en".to_string();
    }
    if id_count > en_count {
        return "id".to_string();
    }
    whisper_lang.to_string()
}

/// Encode mono 16 kHz `f32` samples as a 16-bit PCM WAV byte buffer.
pub fn encode_wav_16k_mono(samples: &[f32]) -> Vec<u8> {
    let sample_rate: u32 = 16_000;
    let channels: u16 = 1;
    let bits_per_sample: u16 = 16;
    let byte_rate = sample_rate * channels as u32 * (bits_per_sample / 8) as u32;
    let block_align = channels * (bits_per_sample / 8);
    let data_len = (samples.len() * 2) as u32;
    let riff_len = 36 + data_len;

    let mut buf = Vec::with_capacity(44 + samples.len() * 2);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&riff_len.to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&channels.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&block_align.to_le_bytes());
    buf.extend_from_slice(&bits_per_sample.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_len.to_le_bytes());
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * (i16::MAX as f32 + 1.0)) as i16;
        buf.extend_from_slice(&v.to_le_bytes());
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconcile_overrides_id_for_clearly_english_text() {
        assert_eq!(
            reconcile_language("This is the best app for me", "id"),
            "en"
        );
    }

    #[test]
    fn reconcile_detects_english_with_single_marker() {
        assert_eq!(reconcile_language("the report is ready", "id"), "en");
        assert_eq!(reconcile_language("what time is it", "id"), "en");
    }

    #[test]
    fn reconcile_detects_indonesian_with_single_marker() {
        assert_eq!(reconcile_language("makan dulu ya", "en"), "id");
        assert_eq!(reconcile_language("belum selesai", "en"), "id");
    }

    #[test]
    fn reconcile_matches_first_and_last_word() {
        // Boundary words must be matched (text is padded with spaces).
        assert_eq!(reconcile_language("the quick brown fox", "id"), "en");
        assert_eq!(reconcile_language("saya suka makan", "en"), "id");
    }

    #[test]
    fn reconcile_trusts_whisper_for_code_switched_text() {
        // When both languages have equal markers, keep Whisper's detection.
        assert_eq!(reconcile_language("the file ini", "id"), "id");
        assert_eq!(reconcile_language("the file ini", "en"), "en");
    }

    #[test]
    fn reconcile_keeps_id_for_actually_indonesian_text() {
        assert_eq!(
            reconcile_language("Saya pergi ke pasar dengan mereka kemarin", "id"),
            "id"
        );
    }

    #[test]
    fn reconcile_defaults_to_whisper_for_short_ambiguous_text() {
        assert_eq!(reconcile_language("yes", "id"), "id");
        assert_eq!(reconcile_language("yes", "en"), "en");
    }

    #[test]
    fn wav_header_is_well_formed() {
        let wav = encode_wav_16k_mono(&[0.0, 0.5, -0.5]);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(wav.len(), 44 + 6);
    }

    #[test]
    fn pick_better_uses_confidence_as_primary_signal() {
        // "id" pass has low confidence (wrong language), "en" pass has high
        // confidence (correct language). Should pick "en" regardless of markers.
        let id_res = TranscriptionResult {
            text: "the system is working today".to_string(),
            confidence: Some(0.3),
            language: "id".to_string(),
            duration_ms: 0,
            segments: Vec::new(),
        };
        let en_res = TranscriptionResult {
            text: "the system is working today".to_string(),
            confidence: Some(0.85),
            language: "en".to_string(),
            duration_ms: 0,
            segments: Vec::new(),
        };
        let winner = pick_better_transcription(id_res, en_res);
        assert_eq!(winner.language, "en");
    }

    #[test]
    fn pick_better_keeps_id_when_confidence_is_higher() {
        // Indonesian audio correctly detected: "id" pass has high confidence,
        // "en" pass has low confidence. Should keep "id".
        let id_res = TranscriptionResult {
            text: "saya pergi ke pasar dengan mereka".to_string(),
            confidence: Some(0.85),
            language: "id".to_string(),
            duration_ms: 0,
            segments: Vec::new(),
        };
        let en_res = TranscriptionResult {
            text: "sahya pergee ke pasar".to_string(),
            confidence: Some(0.3),
            language: "en".to_string(),
            duration_ms: 0,
            segments: Vec::new(),
        };
        let winner = pick_better_transcription(id_res, en_res);
        assert_eq!(winner.language, "id");
    }

    #[test]
    fn pick_better_falls_back_to_markers_on_tie() {
        // Confidence is equal (both 1.0). The "id" pass text has English
        // markers and no Indonesian markers → contradiction → pick "en".
        let id_res = TranscriptionResult::text_only("the system is working", "id");
        let en_res = TranscriptionResult::text_only("the system is working", "en");
        let winner = pick_better_transcription(id_res, en_res);
        assert_eq!(winner.language, "en");
    }

    #[test]
    fn pick_better_trusts_autodetect_when_ambiguous() {
        // Confidence is equal, "id" text has no English markers (no
        // contradiction). Should trust auto-detect ("id").
        let id_res = TranscriptionResult::text_only("halo dunia", "id");
        let en_res = TranscriptionResult::text_only("hello world", "en");
        let winner = pick_better_transcription(id_res, en_res);
        assert_eq!(winner.language, "id");
    }

    #[test]
    fn normalize_language_maps_names() {
        assert_eq!(normalize_language(Some("indonesian")), "id");
        assert_eq!(normalize_language(Some("English")), "en");
        assert_eq!(normalize_language(None), "unknown");
        assert_eq!(normalize_language(Some("")), "unknown");
        assert_eq!(normalize_language(Some("  ")), "unknown");
    }

    #[test]
    fn should_verify_id_skips_high_confidence_and_triggers_low_confidence() {
        let high_conf = TranscriptionResult {
            text: "saya sedang berbicara bahasa indonesia".to_string(),
            confidence: Some(0.85),
            language: "id".to_string(),
            duration_ms: 1000,
            segments: Vec::new(),
        };
        // High confidence ID speech must NOT trigger secondary English verification.
        assert!(!should_verify_id_transcription("auto", &high_conf));

        let low_conf = TranscriptionResult {
            text: "this is actually english".to_string(),
            confidence: Some(0.40),
            language: "id".to_string(),
            duration_ms: 1000,
            segments: Vec::new(),
        };
        // Low confidence ID detection MUST trigger secondary English verification.
        assert!(should_verify_id_transcription("auto", &low_conf));

        // Boundary: exact threshold does not trigger.
        let boundary = TranscriptionResult {
            text: "halo".to_string(),
            confidence: Some(ID_VERIFICATION_CONFIDENCE_THRESHOLD),
            language: "id".to_string(),
            duration_ms: 1000,
            segments: Vec::new(),
        };
        assert!(!should_verify_id_transcription("auto", &boundary));

        // Unknown confidence must trigger verification, not silently skip it.
        let unknown = TranscriptionResult {
            text: "halo".to_string(),
            confidence: None,
            language: "id".to_string(),
            duration_ms: 1000,
            segments: Vec::new(),
        };
        assert!(should_verify_id_transcription("auto", &unknown));

        // Non-auto config must not trigger even with low confidence.
        assert!(!should_verify_id_transcription("id", &low_conf));

        // Non-id detected language must not trigger.
        let en_res = TranscriptionResult {
            text: "hello world".to_string(),
            confidence: Some(0.40),
            language: "en".to_string(),
            duration_ms: 1000,
            segments: Vec::new(),
        };
        assert!(!should_verify_id_transcription("auto", &en_res));
    }

    #[test]
    fn id_verification_threshold_matches_compute_confidence_scale() {
        assert!(
            ID_VERIFICATION_CONFIDENCE_THRESHOLD > 0.0
                && ID_VERIFICATION_CONFIDENCE_THRESHOLD < 1.0
        );

        // avg_logprob = -0.5 maps directly to threshold 0.75 in compute_confidence.
        let target_logprob = (ID_VERIFICATION_CONFIDENCE_THRESHOLD - 1.0) * 2.0;
        let seg = GroqSegment {
            start: None,
            end: None,
            text: None,
            avg_logprob: Some(target_logprob),
        };
        let conf = compute_confidence(&[seg]).expect("confidence computed");
        assert!(
            (conf - ID_VERIFICATION_CONFIDENCE_THRESHOLD).abs() < f32::EPSILON,
            "Threshold {ID_VERIFICATION_CONFIDENCE_THRESHOLD} must equal compute_confidence at avg_logprob {target_logprob}"
        );

        // Confident segment (-0.3 -> 0.85) is >= threshold.
        let confident_seg = GroqSegment {
            start: None,
            end: None,
            text: None,
            avg_logprob: Some(-0.3),
        };
        assert!(
            compute_confidence(&[confident_seg]).expect("confidence computed")
                >= ID_VERIFICATION_CONFIDENCE_THRESHOLD
        );

        // Misdetected segment (-1.2 -> 0.40) is < threshold.
        let doubtful_seg = GroqSegment {
            start: None,
            end: None,
            text: None,
            avg_logprob: Some(-1.2),
        };
        assert!(
            compute_confidence(&[doubtful_seg]).expect("confidence computed")
                < ID_VERIFICATION_CONFIDENCE_THRESHOLD
        );
    }

    #[test]
    fn compute_confidence_is_none_without_logprobs() {
        // Empty segments and segments missing avg_logprob (schema drift) are
        // unknown, never a silently-optimistic 1.0.
        assert_eq!(compute_confidence(&[]), None);
        let no_logprob = GroqSegment {
            start: None,
            end: None,
            text: None,
            avg_logprob: None,
        };
        assert_eq!(compute_confidence(&[no_logprob]), None);
    }

    #[test]
    fn pick_better_falls_back_to_markers_when_confidence_unknown() {
        // One side unknown: skip the numeric comparison and use text markers.
        // "id" text has English markers and no Indonesian ones -> pick "en".
        let id_res = TranscriptionResult {
            text: "the system is working".to_string(),
            confidence: None,
            language: "id".to_string(),
            duration_ms: 0,
            segments: Vec::new(),
        };
        let en_res = TranscriptionResult {
            text: "the system is working".to_string(),
            confidence: Some(0.9),
            language: "en".to_string(),
            duration_ms: 0,
            segments: Vec::new(),
        };
        let winner = pick_better_transcription(id_res, en_res);
        assert_eq!(winner.language, "en");
    }

    #[test]
    fn groq_stt_timeout_covers_max_recording_duration() {
        assert!(
            GROQ_STT_TIMEOUT
                >= Duration::from_secs(crate::commands::runtime::MAX_RECORDING_DURATION_SECS),
            "GROQ_STT_TIMEOUT ({:?}) must be >= MAX_RECORDING_DURATION_SECS ({}s)",
            GROQ_STT_TIMEOUT,
            crate::commands::runtime::MAX_RECORDING_DURATION_SECS
        );
    }
}
