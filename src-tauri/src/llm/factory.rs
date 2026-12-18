//! LLM formatter factory.

use std::sync::Arc;

use async_trait::async_trait;

use super::anthropic::AnthropicLlm;
use super::fallback::FallbackFormatter;
use super::openai_compat::OpenAiCompatibleLlm;
use super::rule_based::RuleBasedFormatter;
use super::types::{AnthropicLlmConfig, LlmEngineKind, OpenAiCompatLlmConfig, RuleBasedConfig};
use super::LlmFormatter;
use crate::error::Result;

struct OffFormatter;

#[async_trait]
impl LlmFormatter for OffFormatter {
    async fn format(
        &self,
        text: &str,
        _mode: &super::types::LlmMode,
        _language: &str,
    ) -> Result<String> {
        Ok(text.to_string())
    }

    async fn translate(&self, text: &str, _source: &str, _target: &str) -> Result<String> {
        Ok(text.to_string())
    }

    fn name(&self) -> &'static str {
        "off"
    }

    fn supports_translation(&self) -> bool {
        false
    }
}

pub struct LlmFactory;

impl LlmFactory {
    pub fn off() -> Arc<dyn LlmFormatter> {
        Arc::new(OffFormatter)
    }

    pub fn rule_based(config: RuleBasedConfig) -> Arc<dyn LlmFormatter> {
        Arc::new(RuleBasedFormatter::new(config))
    }

    pub fn openai_compatible(config: OpenAiCompatLlmConfig) -> Result<Arc<dyn LlmFormatter>> {
        Ok(Arc::new(OpenAiCompatibleLlm::new(config)?))
    }

    pub fn anthropic(config: AnthropicLlmConfig) -> Result<Arc<dyn LlmFormatter>> {
        Ok(Arc::new(AnthropicLlm::new(config)?))
    }

    /// Build a formatter for the selected engine.
    ///
    /// `Off` leaves STT text unchanged. Network/local engines (OpenAI-compatible,
    /// Anthropic) are wrapped so that any failure transparently falls back to
    /// the rule-based cleaner - the pipeline always produces usable output.
    pub fn create(
        kind: LlmEngineKind,
        openai_compat: OpenAiCompatLlmConfig,
        anthropic: AnthropicLlmConfig,
        rule_based: RuleBasedConfig,
    ) -> Result<Arc<dyn LlmFormatter>> {
        match kind {
            LlmEngineKind::Off => Ok(Self::off()),
            LlmEngineKind::RuleBased => Ok(Self::rule_based(rule_based)),
            LlmEngineKind::OpenAiCompatible => Ok(Arc::new(FallbackFormatter::new(
                Self::openai_compatible(openai_compat)?,
                Self::rule_based(rule_based),
            ))),
            LlmEngineKind::Anthropic => Ok(Arc::new(FallbackFormatter::new(
                Self::anthropic(anthropic)?,
                Self::rule_based(rule_based),
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::LlmMode;

    #[tokio::test]
    async fn off_engine_leaves_text_unchanged() {
        let formatter = LlmFactory::create(
            LlmEngineKind::Off,
            OpenAiCompatLlmConfig::default(),
            AnthropicLlmConfig::default(),
            RuleBasedConfig::default(),
        )
        .unwrap();

        let out = formatter
            .format("um halo dunia", &LlmMode::Dictation, "id")
            .await
            .unwrap();

        assert_eq!(out, "um halo dunia");
        assert_eq!(formatter.name(), "off");
    }
}
