//! Shared STT data types.

use serde::{Deserialize, Serialize};

/// One timed transcript segment returned by a timestamp-capable STT engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscriptSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    /// Original unformatted segment text when LLM formatting modified `text`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
}

/// Result of a transcription request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptionResult {
    pub text: String,
    /// Confidence in `[0.0, 1.0]`, or `None` when the provider reported no
    /// signal (missing `avg_logprob` schema drift, or an engine without one).
    pub confidence: Option<f32>,
    /// Detected language: "id", "en", "unknown".
    pub language: String,
    pub duration_ms: u64,
    #[serde(default)]
    pub segments: Vec<TranscriptSegment>,
}

impl TranscriptionResult {
    pub fn text_only(text: impl Into<String>, language: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            confidence: None,
            language: language.into(),
            duration_ms: 0,
            segments: Vec::new(),
        }
    }
}

/// Engine selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SttEngineKind {
    Groq,
    #[serde(rename = "elevenlabs")]
    ElevenLabs,
    Deepgram,
    #[serde(rename = "openai")]
    OpenAi,
    #[serde(rename = "custom_openai")]
    CustomOpenAi,
    WhisperCpp,
}

/// Runtime config passed to a transcription call.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SttConfig {
    /// "auto" or ISO 639-1 language code.
    pub language: String,
    /// Optional hotwords / initial prompt to bias decoding.
    pub initial_prompt: Option<String>,
    /// Individual hotword terms for providers with structured keyterm APIs.
    #[serde(default)]
    pub hotwords: Vec<String>,
    /// Decoding temperature.
    pub temperature: f32,
    /// Request segment timestamps when supported by the provider.
    #[serde(default)]
    pub include_timestamps: bool,
}

impl Default for SttConfig {
    fn default() -> Self {
        Self {
            language: "auto".to_string(),
            initial_prompt: None,
            hotwords: Vec::new(),
            temperature: 0.0,
            include_timestamps: false,
        }
    }
}

/// Groq Whisper REST configuration.
///
/// The API key is never printed: the manual `Debug` below redacts it so a
/// stray `{:?}` in a log cannot leak the key.
#[derive(Clone)]
pub struct GroqSttConfig {
    pub api_key: String,
    pub model: String,
    pub language: String,
    pub temperature: f32,
}

impl std::fmt::Debug for GroqSttConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GroqSttConfig")
            .field("api_key", &"<redacted>")
            .field("model", &self.model)
            .field("language", &self.language)
            .field("temperature", &self.temperature)
            .finish()
    }
}

impl Default for GroqSttConfig {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            model: "whisper-large-v3-turbo".to_string(),
            language: "auto".to_string(),
            temperature: 0.0,
        }
    }
}

/// Local whisper.cpp CLI configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhisperCppConfig {
    pub binary_path: String,
    pub model_path: String,
    pub threads: u32,
}

impl Default for WhisperCppConfig {
    fn default() -> Self {
        Self {
            binary_path: "whisper-cli".to_string(),
            model_path: String::new(),
            threads: 4,
        }
    }
}

/// ElevenLabs Scribe STT configuration.
#[derive(Clone)]
pub struct ElevenLabsSttConfig {
    pub api_key: String,
    pub model: String,
}

impl std::fmt::Debug for ElevenLabsSttConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ElevenLabsSttConfig")
            .field("api_key", &"<redacted>")
            .field("model", &self.model)
            .finish()
    }
}

impl Default for ElevenLabsSttConfig {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            model: "scribe_v2".to_string(),
        }
    }
}

/// Deepgram Nova STT configuration.
#[derive(Clone)]
pub struct DeepgramSttConfig {
    pub api_key: String,
    pub model: String,
}

impl std::fmt::Debug for DeepgramSttConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeepgramSttConfig")
            .field("api_key", &"<redacted>")
            .field("model", &self.model)
            .finish()
    }
}

impl Default for DeepgramSttConfig {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            model: "nova-3".to_string(),
        }
    }
}

/// OpenAI Audio and Custom OpenAI-compatible STT configuration.
#[derive(Clone)]
pub struct OpenAiSttConfig {
    pub api_key: String,
    pub model: String,
    pub base_url: String,
    pub is_custom: bool,
}

impl std::fmt::Debug for OpenAiSttConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenAiSttConfig")
            .field("api_key", &"<redacted>")
            .field("model", &self.model)
            .field("base_url", &self.base_url)
            .field("is_custom", &self.is_custom)
            .finish()
    }
}

impl Default for OpenAiSttConfig {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            model: "gpt-4o-mini-transcribe".to_string(),
            base_url: "https://api.openai.com/v1".to_string(),
            is_custom: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groq_stt_config_debug_redacts_api_key() {
        let config = GroqSttConfig {
            api_key: "super-secret-key".to_string(),
            ..Default::default()
        };
        let rendered = format!("{config:?}");
        assert!(!rendered.contains("super-secret-key"));
        assert!(rendered.contains("<redacted>"));
        assert!(rendered.contains("whisper-large-v3-turbo"));
    }
}
