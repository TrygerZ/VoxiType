//! Mandor-owned contract tests for v0.9.0 U2.1:
//! - SSRF-hardened API base URL validation and loopback detection
//! - Additive STT and LLM engine kinds, configs, serde contracts, and Debug redaction
//! - 30-language prompt mapping for formatting and translation

use std::time::Duration;

use crate::error::ErrorCode;
use crate::llm::prompts::{format_user_prefix, system_prompt, translation_prompt};
use crate::llm::{AnthropicLlmConfig, LlmEngineKind, LlmMode, OpenAiCompatLlmConfig};
use crate::stt::{
    DeepgramSttConfig, ElevenLabsSttConfig, OpenAiSttConfig, SttConfig, SttEngineKind,
};
use crate::util::{api_http_client, is_loopback_url, validate_api_base_url};

#[test]
fn validate_api_base_url_accepts_https_remote_and_normalizes_trailing_slash() {
    assert_eq!(
        validate_api_base_url("https://api.openai.com/v1").unwrap(),
        "https://api.openai.com/v1"
    );
    assert_eq!(
        validate_api_base_url("  https://api.openai.com/v1/  ").unwrap(),
        "https://api.openai.com/v1"
    );
    assert_eq!(
        validate_api_base_url("https://generativelanguage.googleapis.com/v1beta/openai/").unwrap(),
        "https://generativelanguage.googleapis.com/v1beta/openai"
    );
}

#[test]
fn validate_api_base_url_accepts_http_loopback_only() {
    assert_eq!(
        validate_api_base_url("http://localhost:11434/v1").unwrap(),
        "http://localhost:11434/v1"
    );
    assert_eq!(
        validate_api_base_url("http://127.0.0.1:1234/v1/").unwrap(),
        "http://127.0.0.1:1234/v1"
    );
    assert_eq!(
        validate_api_base_url("http://[::1]:8080/v1").unwrap(),
        "http://[::1]:8080/v1"
    );
}

#[test]
fn validate_api_base_url_rejects_ssrf_cleartext_and_malformed_inputs() {
    let rejected = [
        "",
        "   ",
        "http://api.openai.com/v1",
        "http://evil.example.com/v1",
        "http://192.168.1.10:11434/v1",
        "http://10.0.0.1/v1",
        "http://169.254.169.254/latest/meta-data",
        "https://169.254.169.254/latest/meta-data",
        "https://[fe80::1]/v1",
        "http://0.0.0.0:11434/v1",
        "http://[::]:11434/v1",
        "file:///etc/passwd",
        "ftp://example.com/v1",
        "https://user:pass@api.openai.com/v1",
        "https://api.openai.com\\@evil.com/v1",
        "https://api.openai.com/v1\nX-Injected: 1",
        "https://api.openai.com/v1?key=1",
        "https://api.openai.com/v1#frag",
    ];
    for candidate in rejected {
        let err = validate_api_base_url(candidate)
            .expect_err(&format!("expected URL '{candidate}' to be rejected"));
        assert_eq!(
            err.code,
            ErrorCode::InvalidInput,
            "expected InvalidInput for '{candidate}', got {err:?}"
        );
    }
}

#[test]
fn is_loopback_url_distinguishes_local_from_remote() {
    assert!(is_loopback_url("http://localhost:11434/v1"));
    assert!(is_loopback_url("http://127.0.0.1:8080/v1"));
    assert!(is_loopback_url("http://[::1]:1234/v1"));
    assert!(is_loopback_url("https://localhost:8443/v1"));
    assert!(!is_loopback_url("https://api.openai.com/v1"));
    assert!(!is_loopback_url("https://api.groq.com/openai/v1"));
    assert!(!is_loopback_url(""));
    assert!(!is_loopback_url("not-a-url"));
}

#[test]
fn api_http_client_builds_successfully() {
    let client = api_http_client().expect("api_http_client builds");
    drop(client);
}

#[test]
fn stt_engine_kind_serde_matches_frozen_typescript_ids() {
    let cases = [
        (SttEngineKind::Groq, "\"groq\""),
        (SttEngineKind::ElevenLabs, "\"elevenlabs\""),
        (SttEngineKind::Deepgram, "\"deepgram\""),
        (SttEngineKind::OpenAi, "\"openai\""),
        (SttEngineKind::CustomOpenAi, "\"custom_openai\""),
        (SttEngineKind::WhisperCpp, "\"whisper_cpp\""),
    ];
    for (kind, expected_json) in cases {
        let json = serde_json::to_string(&kind).unwrap();
        assert_eq!(json, expected_json);
        let parsed: SttEngineKind = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, kind);
    }
}

#[test]
fn stt_config_hotwords_defaults_empty_on_deserialization() {
    let legacy_json = r#"{"language":"auto","initial_prompt":null,"temperature":0.0}"#;
    let parsed: SttConfig = serde_json::from_str(legacy_json).unwrap();
    assert!(parsed.hotwords.is_empty());
    assert!(SttConfig::default().hotwords.is_empty());
}

#[test]
fn new_stt_configs_redact_api_keys_and_have_expected_defaults() {
    let eleven = ElevenLabsSttConfig {
        api_key: "xi-secret-token".to_string(),
        ..Default::default()
    };
    assert_eq!(eleven.model, "scribe_v2");
    let eleven_dbg = format!("{eleven:?}");
    assert!(!eleven_dbg.contains("xi-secret-token"));
    assert!(eleven_dbg.contains("<redacted>"));

    let dg = DeepgramSttConfig {
        api_key: "dg-secret-token".to_string(),
        ..Default::default()
    };
    assert_eq!(dg.model, "nova-3");
    let dg_dbg = format!("{dg:?}");
    assert!(!dg_dbg.contains("dg-secret-token"));
    assert!(dg_dbg.contains("<redacted>"));

    let oai = OpenAiSttConfig {
        api_key: "sk-secret-token".to_string(),
        ..Default::default()
    };
    assert_eq!(oai.model, "gpt-4o-mini-transcribe");
    assert_eq!(oai.base_url, "https://api.openai.com/v1");
    assert!(!oai.is_custom);
    let oai_dbg = format!("{oai:?}");
    assert!(!oai_dbg.contains("sk-secret-token"));
    assert!(oai_dbg.contains("<redacted>"));
}

#[test]
fn llm_engine_kind_and_configs_match_frozen_contract() {
    let cases = [
        (LlmEngineKind::Off, "\"off\""),
        (LlmEngineKind::RuleBased, "\"rule_based\""),
        (LlmEngineKind::OpenAiCompatible, "\"openai_compatible\""),
        (LlmEngineKind::Anthropic, "\"anthropic\""),
    ];
    for (kind, expected_json) in cases {
        let json = serde_json::to_string(&kind).unwrap();
        assert_eq!(json, expected_json);
        let parsed: LlmEngineKind = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, kind);
    }

    let compat = OpenAiCompatLlmConfig {
        api_key: "compat-secret-key".to_string(),
        ..Default::default()
    };
    assert_eq!(compat.provider_id, "groq");
    assert_eq!(compat.base_url, "https://api.groq.com/openai/v1");
    assert_eq!(compat.model, "llama-3.1-8b-instant");
    assert_eq!(compat.request_timeout, Duration::from_secs(30));
    assert!(!compat.is_local);
    let compat_dbg = format!("{compat:?}");
    assert!(!compat_dbg.contains("compat-secret-key"));
    assert!(compat_dbg.contains("<redacted>"));

    let anthropic = AnthropicLlmConfig {
        api_key: "sk-ant-secret-key".to_string(),
        ..Default::default()
    };
    assert_eq!(anthropic.model, "claude-haiku-4-5");
    assert_eq!(anthropic.request_timeout, Duration::from_secs(30));
    let anthropic_dbg = format!("{anthropic:?}");
    assert!(!anthropic_dbg.contains("sk-ant-secret-key"));
    assert!(anthropic_dbg.contains("<redacted>"));
}

#[test]
fn prompts_map_all_30_catalog_languages_for_formatting_and_translation() {
    let languages = [
        ("id", "Indonesian"),
        ("en", "English"),
        ("ms", "Malay"),
        ("zh", "Chinese"),
        ("ja", "Japanese"),
        ("ko", "Korean"),
        ("es", "Spanish"),
        ("fr", "French"),
        ("de", "German"),
        ("pt", "Portuguese"),
        ("it", "Italian"),
        ("nl", "Dutch"),
        ("ru", "Russian"),
        ("ar", "Arabic"),
        ("hi", "Hindi"),
        ("th", "Thai"),
        ("vi", "Vietnamese"),
        ("tl", "Tagalog"),
        ("tr", "Turkish"),
        ("pl", "Polish"),
        ("uk", "Ukrainian"),
        ("sv", "Swedish"),
        ("da", "Danish"),
        ("no", "Norwegian"),
        ("fi", "Finnish"),
        ("cs", "Czech"),
        ("el", "Greek"),
        ("he", "Hebrew"),
        ("ro", "Romanian"),
        ("hu", "Hungarian"),
    ];
    assert_eq!(languages.len(), 30);

    for (code, expected_name) in languages {
        let sys = system_prompt(&LlmMode::Dictation, code);
        assert!(
            sys.contains(expected_name),
            "system_prompt({code}) should name {expected_name}, got: {sys}"
        );
        let prefix = format_user_prefix(code);
        assert!(
            prefix.contains(expected_name),
            "format_user_prefix({code}) should name {expected_name}, got: {prefix}"
        );
        let tr = translation_prompt(code, "en");
        assert!(
            tr.contains(&format!("from {expected_name} to English")),
            "translation_prompt({code}, en) should name {expected_name}, got: {tr}"
        );
    }

    let generic = system_prompt(&LlmMode::Dictation, "all");
    assert!(generic.contains("exact same language as the input dictated text"));
    let tr_auto = translation_prompt("auto", "ja");
    assert!(tr_auto.contains("automatically detected input language"));
    assert!(tr_auto.contains("Japanese"));
}
