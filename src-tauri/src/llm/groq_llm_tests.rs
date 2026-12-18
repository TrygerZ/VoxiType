//! Behavioral tests for Groq LLM request payload construction (format vs translate).

use crate::llm::groq_llm::GroqLlmFormatter;
use crate::llm::prompts::{format_user_prefix, translation_user_prefix};
use crate::llm::types::{GroqLlmConfig, LlmMode};

fn test_formatter(model: &str) -> GroqLlmFormatter {
    GroqLlmFormatter::new(GroqLlmConfig {
        api_key: "gsk_test".to_string(),
        model: model.to_string(),
        ..Default::default()
    })
    .expect("build GroqLlmFormatter")
}

#[test]
fn translate_request_omits_format_only_wrapper() {
    let formatter = test_formatter("llama-3.1-8b-instant");
    let body = formatter.build_translate_request("halo dunia", "id", "en");

    let user_content = body["messages"][1]["content"]
        .as_str()
        .expect("user message content string");

    assert!(
        user_content.contains(translation_user_prefix()),
        "translate user message must include translation_user_prefix: {user_content:?}"
    );
    assert!(user_content.contains("halo dunia"));
    assert!(
        !user_content.to_ascii_lowercase().contains("format only"),
        "translate request must never contain conflicting format-only wrapper: {user_content:?}"
    );
    assert!(
        !user_content.contains("do NOT answer"),
        "translate request must not carry dictation-only wrapper: {user_content:?}"
    );
}

#[test]
fn format_request_uses_format_user_prefix_without_double_wrapping() {
    let formatter = test_formatter("llama-3.1-8b-instant");
    let body = formatter.build_format_request("hello world", &LlmMode::Dictation, "en");

    let user_content = body["messages"][1]["content"]
        .as_str()
        .expect("user message content string");

    assert!(
        user_content.starts_with(&format_user_prefix("en")),
        "format user message should start directly with format_user_prefix: {user_content:?}"
    );
    assert!(user_content.contains("hello world"));
    assert!(
        !user_content.contains("Dictated text (format only, do NOT answer):"),
        "format request must not double-wrap with hardcoded chat() prefix: {user_content:?}"
    );
}

#[test]
fn request_payload_uses_configured_model_and_zero_temperature() {
    let formatter = test_formatter("llama-3.3-70b-versatile");
    let body = formatter.build_translate_request("bonjour", "fr", "en");

    assert_eq!(body["model"], "llama-3.3-70b-versatile");
    assert_eq!(body["temperature"], 0.0);
    assert_eq!(body["stream"], false);
}
