//! STT engine factory.

use std::sync::Arc;

use super::deepgram_stt::DeepgramSttEngine;
use super::elevenlabs_stt::ElevenLabsSttEngine;
use super::groq_stt::GroqSttEngine;
use super::openai_stt::OpenAiSttEngine;
use super::types::{
    DeepgramSttConfig, ElevenLabsSttConfig, GroqSttConfig, OpenAiSttConfig, SttEngineKind,
    WhisperCppConfig,
};
use super::whisper_cpp::WhisperCppEngine;
use super::whisper_server::{WhisperServerConfig, WhisperServerEngine, WhisperServerManager};
use super::SttEngine;
use crate::error::Result;

/// Builds speech-to-text engines.
pub struct SttFactory;

impl SttFactory {
    pub fn groq(config: GroqSttConfig) -> Result<Arc<dyn SttEngine>> {
        Ok(Arc::new(GroqSttEngine::new(config)?))
    }

    pub fn whisper_cpp(config: WhisperCppConfig) -> Arc<dyn SttEngine> {
        Arc::new(WhisperCppEngine::new(config))
    }

    pub fn whisper_server(
        manager: Arc<WhisperServerManager>,
        config: WhisperServerConfig,
    ) -> Arc<dyn SttEngine> {
        Arc::new(WhisperServerEngine::new(manager, config))
    }

    pub fn elevenlabs(config: ElevenLabsSttConfig) -> Result<Arc<dyn SttEngine>> {
        Ok(Arc::new(ElevenLabsSttEngine::new(config)?))
    }

    pub fn deepgram(config: DeepgramSttConfig) -> Result<Arc<dyn SttEngine>> {
        Ok(Arc::new(DeepgramSttEngine::new(config)?))
    }

    pub fn openai(config: OpenAiSttConfig) -> Result<Arc<dyn SttEngine>> {
        Ok(Arc::new(OpenAiSttEngine::new(config)?))
    }

    pub fn create(
        kind: SttEngineKind,
        groq: GroqSttConfig,
        elevenlabs: ElevenLabsSttConfig,
        deepgram: DeepgramSttConfig,
        openai: OpenAiSttConfig,
        whisper_cpp: WhisperCppConfig,
    ) -> Result<Arc<dyn SttEngine>> {
        match kind {
            SttEngineKind::Groq => Self::groq(groq),
            SttEngineKind::ElevenLabs => Self::elevenlabs(elevenlabs),
            SttEngineKind::Deepgram => Self::deepgram(deepgram),
            SttEngineKind::OpenAi | SttEngineKind::CustomOpenAi => Self::openai(openai),
            SttEngineKind::WhisperCpp => Ok(Self::whisper_cpp(whisper_cpp)),
        }
    }
}
