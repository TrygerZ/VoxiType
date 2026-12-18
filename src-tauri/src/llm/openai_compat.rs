//! Unified OpenAI-compatible LLM client and provider preset catalog.

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::json;

use super::prompts::{
    format_user_prefix, system_prompt, translation_prompt, translation_user_prefix,
};
use super::types::{LlmMode, OpenAiCompatLlmConfig};
use super::{
    effective_max_tokens, map_llm_transport_error, normalize_model_ids, read_llm_response,
    LlmFormatter, LLM_MAX_RETRIES, LLM_RETRY_BASE_DELAY, TEST_CONNECTION_MAX_TOKENS,
    TEST_CONNECTION_PROMPT,
};
use crate::error::{AppError, Result};
use crate::util::{api_http_client, is_loopback_url, retry_with_backoff, validate_api_base_url};

const PROVIDER_LABEL: &str = "OpenAI-compatible";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LlmProviderPreset {
    pub id: &'static str,
    pub base_url: &'static str,
    pub default_model: &'static str,
    pub is_local: bool,
    pub api_key_setting: Option<&'static str>,
}

const PRESETS: &[LlmProviderPreset] = &[
    LlmProviderPreset {
        id: "groq",
        base_url: "https://api.groq.com/openai/v1",
        default_model: "llama-3.1-8b-instant",
        is_local: false,
        api_key_setting: Some("groq_llm_api_key"),
    },
    LlmProviderPreset {
        id: "openai",
        base_url: "https://api.openai.com/v1",
        default_model: "gpt-4o-mini",
        is_local: false,
        api_key_setting: Some("openai_llm_api_key"),
    },
    LlmProviderPreset {
        id: "gemini",
        base_url: "https://generativelanguage.googleapis.com/v1beta/openai",
        default_model: "gemini-2.5-flash",
        is_local: false,
        api_key_setting: Some("gemini_api_key"),
    },
    LlmProviderPreset {
        id: "openrouter",
        base_url: "https://openrouter.ai/api/v1",
        default_model: "meta-llama/llama-3.1-8b-instruct",
        is_local: false,
        api_key_setting: Some("openrouter_api_key"),
    },
    LlmProviderPreset {
        id: "deepseek",
        base_url: "https://api.deepseek.com/v1",
        default_model: "deepseek-chat",
        is_local: false,
        api_key_setting: Some("deepseek_api_key"),
    },
    LlmProviderPreset {
        id: "mistral",
        base_url: "https://api.mistral.ai/v1",
        default_model: "mistral-small-latest",
        is_local: false,
        api_key_setting: Some("mistral_api_key"),
    },
    LlmProviderPreset {
        id: "cerebras",
        base_url: "https://api.cerebras.ai/v1",
        default_model: "llama3.1-8b",
        is_local: false,
        api_key_setting: Some("cerebras_api_key"),
    },
    LlmProviderPreset {
        id: "custom_cloud",
        base_url: "",
        default_model: "",
        is_local: false,
        api_key_setting: Some("custom_llm_api_key"),
    },
    LlmProviderPreset {
        id: "local_ollama",
        base_url: "http://localhost:11434/v1",
        default_model: "qwen2.5:3b",
        is_local: true,
        api_key_setting: Some("custom_llm_api_key"),
    },
    LlmProviderPreset {
        id: "local_lm_studio",
        base_url: "http://localhost:1234/v1",
        default_model: "",
        is_local: true,
        api_key_setting: Some("custom_llm_api_key"),
    },
    LlmProviderPreset {
        id: "local_llama_server",
        base_url: "http://localhost:8080/v1",
        default_model: "",
        is_local: true,
        api_key_setting: Some("custom_llm_api_key"),
    },
    LlmProviderPreset {
        id: "custom_local",
        base_url: "http://localhost:11434/v1",
        default_model: "",
        is_local: true,
        api_key_setting: Some("custom_llm_api_key"),
    },
];

pub fn all_presets() -> &'static [LlmProviderPreset] {
    PRESETS
}

pub fn preset_by_id(id: &str) -> Option<LlmProviderPreset> {
    PRESETS.iter().copied().find(|preset| preset.id == id)
}

#[derive(Debug, Deserialize)]
struct ChatResponse {
    #[serde(default)]
    choices: Vec<ChatChoice>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    #[serde(default)]
    message: ChatMessage,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct ChatMessage {
    #[serde(default)]
    content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ModelsResponse {
    #[serde(default)]
    data: Vec<ModelEntry>,
}

#[derive(Debug, Deserialize)]
struct ModelEntry {
    id: String,
}

fn validate_key<'a>(api_key: &'a str, base_url: &str, is_local: bool) -> Result<&'a str> {
    let key = api_key.trim();
    if key.is_empty() && !is_local && !is_loopback_url(base_url) {
        return Err(AppError::llm_api_key_missing("LLM API key is not set"));
    }
    Ok(key)
}

fn require_model(model: &str) -> Result<&str> {
    let trimmed = model.trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid_input("LLM model cannot be empty"));
    }
    Ok(trimmed)
}

fn parse_chat_response(body: &str) -> Result<String> {
    let parsed: ChatResponse = serde_json::from_str(body)?;
    let choice = parsed.choices.into_iter().next();
    if let Some(ref c) = choice {
        if c.finish_reason.as_deref() == Some("length") {
            return Err(AppError::llm(
                "LLM response truncated because it reached max_tokens",
            ));
        }
    }
    let content = choice.and_then(|c| c.message.content).unwrap_or_default();
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err(AppError::llm("LLM returned an empty completion"));
    }
    Ok(trimmed.to_string())
}

pub struct OpenAiCompatibleLlm {
    client: reqwest::Client,
    config: OpenAiCompatLlmConfig,
}

impl OpenAiCompatibleLlm {
    pub fn new(mut config: OpenAiCompatLlmConfig) -> Result<Self> {
        config.base_url = validate_api_base_url(&config.base_url)?;
        let client = api_http_client()?;
        Ok(Self { client, config })
    }

    pub async fn fetch_models(
        base_url: &str,
        api_key: &str,
        is_local: bool,
    ) -> Result<Vec<String>> {
        let validated = validate_api_base_url(base_url)?;
        let key = validate_key(api_key, &validated, is_local)?;
        let url = format!("{validated}/models");
        let mut req = api_http_client()?.get(&url);
        if !key.is_empty() {
            req = req.bearer_auth(key);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| map_llm_transport_error(e, PROVIDER_LABEL))?;
        let body = read_llm_response(resp, PROVIDER_LABEL).await?;
        let parsed: ModelsResponse = serde_json::from_str(&body)?;
        Ok(normalize_model_ids(parsed.data.into_iter().map(|m| m.id)))
    }

    pub async fn test_connection(config: &OpenAiCompatLlmConfig) -> Result<()> {
        let validated = validate_api_base_url(&config.base_url)?;
        let model = require_model(&config.model)?;
        let key = validate_key(&config.api_key, &validated, config.is_local)?;
        let body = json!({
            "model": model,
            "messages": [{ "role": "user", "content": TEST_CONNECTION_PROMPT }],
            "temperature": 0.0,
            "max_tokens": TEST_CONNECTION_MAX_TOKENS,
            "stream": false,
        });
        let url = format!("{validated}/chat/completions");
        let mut req = api_http_client()?
            .post(&url)
            .timeout(config.request_timeout)
            .json(&body);
        if !key.is_empty() {
            req = req.bearer_auth(key);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| map_llm_transport_error(e, PROVIDER_LABEL))?;
        let resp_body = read_llm_response(resp, PROVIDER_LABEL).await?;
        let _: ChatResponse = serde_json::from_str(&resp_body)?;
        Ok(())
    }

    fn build_chat_body(
        &self,
        model: &str,
        system: &str,
        user: &str,
        max_tokens: u32,
    ) -> serde_json::Value {
        json!({
            "model": model,
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": user },
            ],
            "temperature": self.config.temperature,
            "max_tokens": max_tokens,
            "stream": false,
        })
    }

    async fn send_once(&self, body: &serde_json::Value, api_key: &str) -> Result<String> {
        let url = format!("{}/chat/completions", self.config.base_url);
        let mut req = self
            .client
            .post(&url)
            .timeout(self.config.request_timeout)
            .json(body);
        if !api_key.is_empty() {
            req = req.bearer_auth(api_key);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| map_llm_transport_error(e, PROVIDER_LABEL))?;
        read_llm_response(resp, PROVIDER_LABEL).await
    }

    async fn chat(&self, system: &str, user: &str, max_tokens: u32) -> Result<String> {
        let model = require_model(&self.config.model)?;
        let api_key = validate_key(
            &self.config.api_key,
            &self.config.base_url,
            self.config.is_local,
        )?;
        let body = self.build_chat_body(model, system, user, max_tokens);
        let resp_body = retry_with_backoff(LLM_MAX_RETRIES, LLM_RETRY_BASE_DELAY, || {
            let body = body.clone();
            async move { self.send_once(&body, api_key).await }
        })
        .await?;
        parse_chat_response(&resp_body)
    }
}

#[async_trait]
impl LlmFormatter for OpenAiCompatibleLlm {
    async fn format(&self, text: &str, mode: &LlmMode, language: &str) -> Result<String> {
        let system = system_prompt(mode, language);
        let user = format!("{}\n\n{text}", format_user_prefix(language));
        let max_tokens = effective_max_tokens(text, self.config.max_tokens);
        self.chat(&system, &user, max_tokens).await
    }

    async fn translate(&self, text: &str, source: &str, target: &str) -> Result<String> {
        let system = translation_prompt(source, target);
        let user = format!("{}\n\n{text}", translation_user_prefix());
        let max_tokens = effective_max_tokens(text, self.config.max_tokens);
        self.chat(&system, &user, max_tokens).await
    }

    fn name(&self) -> &'static str {
        if self.config.is_local {
            "openai_compat_local"
        } else {
            "openai_compat_cloud"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorCode;

    #[test]
    fn cloud_name_is_openai_compat_cloud() {
        let llm = OpenAiCompatibleLlm::new(OpenAiCompatLlmConfig::default()).unwrap();
        assert_eq!(llm.name(), "openai_compat_cloud");
    }

    #[tokio::test]
    async fn remote_cloud_rejects_empty_api_key() {
        let llm = OpenAiCompatibleLlm::new(OpenAiCompatLlmConfig::default()).unwrap();
        let err = llm
            .format("hello", &LlmMode::Dictation, "en")
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::LlmApiKeyInvalid);

        let fetch_err = OpenAiCompatibleLlm::fetch_models("https://api.openai.com/v1", "  ", false)
            .await
            .unwrap_err();
        assert_eq!(fetch_err.code, ErrorCode::LlmApiKeyInvalid);
    }

    #[tokio::test]
    async fn test_connection_rejects_empty_model() {
        let cfg = OpenAiCompatLlmConfig {
            api_key: "sk-test".to_string(),
            model: "   ".to_string(),
            ..Default::default()
        };
        let err = OpenAiCompatibleLlm::test_connection(&cfg)
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidInput);
    }
}
