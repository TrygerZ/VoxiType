//! Anthropic Messages API LLM adapter.

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::json;

use super::prompts::{
    format_user_prefix, system_prompt, translation_prompt, translation_user_prefix,
};
use super::types::{AnthropicLlmConfig, LlmMode};
use super::{
    effective_max_tokens, map_llm_transport_error, normalize_model_ids, read_llm_response,
    LlmFormatter, LLM_MAX_RETRIES, LLM_RETRY_BASE_DELAY, TEST_CONNECTION_MAX_TOKENS,
    TEST_CONNECTION_PROMPT,
};
use crate::error::{AppError, Result};
use crate::util::{api_http_client, retry_with_backoff, validate_api_base_url};

pub const DEFAULT_ANTHROPIC_BASE_URL: &str = "https://api.anthropic.com";
pub const ANTHROPIC_VERSION: &str = "2023-06-01";

const PROVIDER_LABEL: &str = "Anthropic";
const ANTHROPIC_API_KEY_HEADER: &str = "x-api-key";
const ANTHROPIC_VERSION_HEADER: &str = "anthropic-version";

#[derive(Debug, Deserialize)]
struct AnthropicResponse {
    #[serde(default)]
    content: Vec<AnthropicContentBlock>,
    #[serde(default)]
    stop_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AnthropicContentBlock {
    #[serde(rename = "type", default)]
    block_type: String,
    #[serde(default)]
    text: Option<String>,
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

fn require_api_key(api_key: &str) -> Result<&str> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err(AppError::llm_api_key_missing(
            "Anthropic API key is not set",
        ));
    }
    Ok(key)
}

fn require_model(model: &str) -> Result<&str> {
    let trimmed = model.trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid_input("Anthropic model cannot be empty"));
    }
    Ok(trimmed)
}

fn parse_messages_response(body: &str) -> Result<String> {
    let parsed: AnthropicResponse = serde_json::from_str(body)?;
    if parsed.stop_reason.as_deref() == Some("max_tokens") {
        return Err(AppError::llm(
            "Anthropic response truncated because it reached max_tokens",
        ));
    }
    let combined: String = parsed
        .content
        .into_iter()
        .filter(|block| block.block_type == "text")
        .filter_map(|block| block.text)
        .collect();
    let trimmed = combined.trim();
    if trimmed.is_empty() {
        return Err(AppError::llm("Anthropic returned an empty completion"));
    }
    Ok(trimmed.to_string())
}

pub struct AnthropicLlm {
    client: reqwest::Client,
    config: AnthropicLlmConfig,
    base_url: String,
}

impl AnthropicLlm {
    pub fn new(config: AnthropicLlmConfig) -> Result<Self> {
        Self::with_base_url(config, DEFAULT_ANTHROPIC_BASE_URL.to_string())
    }

    pub fn with_base_url(config: AnthropicLlmConfig, base_url: String) -> Result<Self> {
        let base_url = validate_api_base_url(&base_url)?;
        let client = api_http_client()?;
        Ok(Self {
            client,
            config,
            base_url,
        })
    }

    pub async fn fetch_models(api_key: &str, base_url: Option<&str>) -> Result<Vec<String>> {
        let validated = validate_api_base_url(base_url.unwrap_or(DEFAULT_ANTHROPIC_BASE_URL))?;
        let key = require_api_key(api_key)?;
        let url = format!("{validated}/v1/models");
        let resp = api_http_client()?
            .get(&url)
            .header(ANTHROPIC_API_KEY_HEADER, key)
            .header(ANTHROPIC_VERSION_HEADER, ANTHROPIC_VERSION)
            .send()
            .await
            .map_err(|e| map_llm_transport_error(e, PROVIDER_LABEL))?;
        let body = read_llm_response(resp, PROVIDER_LABEL).await?;
        let parsed: ModelsResponse = serde_json::from_str(&body)?;
        Ok(normalize_model_ids(parsed.data.into_iter().map(|m| m.id)))
    }

    pub async fn test_connection(
        config: &AnthropicLlmConfig,
        base_url: Option<&str>,
    ) -> Result<()> {
        let validated = validate_api_base_url(base_url.unwrap_or(DEFAULT_ANTHROPIC_BASE_URL))?;
        let key = require_api_key(&config.api_key)?;
        let model = require_model(&config.model)?;
        let url = format!("{validated}/v1/messages");
        let body = json!({
            "model": model,
            "max_tokens": TEST_CONNECTION_MAX_TOKENS,
            "messages": [{ "role": "user", "content": TEST_CONNECTION_PROMPT }],
            "temperature": 0.0,
        });
        let resp = api_http_client()?
            .post(&url)
            .header(ANTHROPIC_API_KEY_HEADER, key)
            .header(ANTHROPIC_VERSION_HEADER, ANTHROPIC_VERSION)
            .timeout(config.request_timeout)
            .json(&body)
            .send()
            .await
            .map_err(|e| map_llm_transport_error(e, PROVIDER_LABEL))?;
        let resp_body = read_llm_response(resp, PROVIDER_LABEL).await?;
        let _: AnthropicResponse = serde_json::from_str(&resp_body)?;
        Ok(())
    }

    async fn send_once(&self, body: &serde_json::Value, api_key: &str) -> Result<String> {
        let url = format!("{}/v1/messages", self.base_url);
        let resp = self
            .client
            .post(&url)
            .header(ANTHROPIC_API_KEY_HEADER, api_key)
            .header(ANTHROPIC_VERSION_HEADER, ANTHROPIC_VERSION)
            .timeout(self.config.request_timeout)
            .json(body)
            .send()
            .await
            .map_err(|e| map_llm_transport_error(e, PROVIDER_LABEL))?;
        read_llm_response(resp, PROVIDER_LABEL).await
    }

    async fn send_messages(&self, system: &str, user: &str, max_tokens: u32) -> Result<String> {
        let api_key = require_api_key(&self.config.api_key)?;
        let model = require_model(&self.config.model)?;
        let body = json!({
            "model": model,
            "max_tokens": max_tokens,
            "system": system,
            "messages": [{ "role": "user", "content": user }],
            "temperature": 0.0,
        });
        let resp_body = retry_with_backoff(LLM_MAX_RETRIES, LLM_RETRY_BASE_DELAY, || {
            let body = body.clone();
            async move { self.send_once(&body, api_key).await }
        })
        .await?;
        parse_messages_response(&resp_body)
    }
}

#[async_trait]
impl LlmFormatter for AnthropicLlm {
    async fn format(&self, text: &str, mode: &LlmMode, language: &str) -> Result<String> {
        let system = system_prompt(mode, language);
        let user = format!("{}\n\n{text}", format_user_prefix(language));
        let max_tokens = effective_max_tokens(text, self.config.max_tokens);
        self.send_messages(&system, &user, max_tokens).await
    }

    async fn translate(&self, text: &str, source: &str, target: &str) -> Result<String> {
        let system = translation_prompt(source, target);
        let user = format!("{}\n\n{text}", translation_user_prefix());
        let max_tokens = effective_max_tokens(text, self.config.max_tokens);
        self.send_messages(&system, &user, max_tokens).await
    }

    fn name(&self) -> &'static str {
        "anthropic"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorCode;

    #[test]
    fn parse_messages_ignores_non_text_blocks_and_rejects_empty() {
        let body = r#"{"content":[{"type":"thinking","text":"ignore"},{"type":"text","text":"Hi"}],"stop_reason":"end_turn"}"#;
        assert_eq!(parse_messages_response(body).unwrap(), "Hi");

        let empty = r#"{"content":[{"type":"text","text":"   "}],"stop_reason":"end_turn"}"#;
        let err = parse_messages_response(empty).unwrap_err();
        assert_eq!(err.code, ErrorCode::LlmApiError);
    }

    #[tokio::test]
    async fn rejects_empty_key_and_bad_url() {
        let llm = AnthropicLlm::new(AnthropicLlmConfig::default()).unwrap();
        let err = llm
            .format("hello", &LlmMode::Dictation, "en")
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::LlmApiKeyInvalid);

        let url_err = AnthropicLlm::fetch_models("sk-ant", Some("http://example.com"))
            .await
            .unwrap_err();
        assert_eq!(url_err.code, ErrorCode::InvalidInput);
    }
}
