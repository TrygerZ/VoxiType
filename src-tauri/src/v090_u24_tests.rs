//! Mandor-owned contract tests for v0.9.0 U2.4:
//! - Unified OpenAiCompatibleLlm (chat/completions, translate without Do NOT translate,
//!   truncation rejection, empty rejection, local optional key, fetch_models, presets, SSRF check)
//! - AnthropicLlm (x-api-key + anthropic-version, content concatenation, max_tokens rejection,
//!   fetch_models, test_connection)

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::error::ErrorCode;
use crate::llm::anthropic::{AnthropicLlm, ANTHROPIC_VERSION};
use crate::llm::openai_compat::{all_presets, preset_by_id, OpenAiCompatibleLlm};
use crate::llm::{AnthropicLlmConfig, LlmFactory, LlmFormatter, LlmMode, OpenAiCompatLlmConfig};

#[derive(Debug, Clone)]
struct CapturedRequest {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl CapturedRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

fn spawn_mock_llm(
    responses: Vec<(u16, &'static str)>,
) -> (
    String,
    Arc<Mutex<Vec<CapturedRequest>>>,
    thread::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().unwrap();
    let captured = Arc::new(Mutex::new(Vec::new()));
    let captured_bg = captured.clone();

    let handle = thread::spawn(move || {
        for (status, body) in responses {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let req = read_http_request(&mut stream);
            captured_bg.lock().unwrap().push(req);
            let reason = match status {
                200 => "OK",
                401 => "Unauthorized",
                _ => "Error",
            };
            let resp = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
        }
    });

    (
        format!("http://127.0.0.1:{}", addr.port()),
        captured,
        handle,
    )
}

fn read_http_request(stream: &mut std::net::TcpStream) -> CapturedRequest {
    let mut buf = Vec::new();
    let mut header_end = None;
    let mut tmp = [0u8; 4096];

    while header_end.is_none() {
        let n = stream.read(&mut tmp).unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        header_end = buf.windows(4).position(|w| w == b"\r\n\r\n");
    }

    let split = header_end.map(|i| i + 4).unwrap_or(buf.len());
    let header_str = String::from_utf8_lossy(&buf[..split]).into_owned();
    let mut lines = header_str.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("").to_string();

    let mut headers = Vec::new();
    let mut content_length: usize = 0;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_string();
            let val = v.trim().to_string();
            if key.eq_ignore_ascii_case("content-length") {
                content_length = val.parse().unwrap_or(0);
            }
            headers.push((key, val));
        }
    }

    let mut body = buf[split..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut tmp).unwrap_or(0);
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(content_length);

    CapturedRequest {
        method,
        target,
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    }
}

#[test]
fn openai_compat_preset_catalog_covers_all_cloud_and_local_presets() {
    let presets = all_presets();
    let expected_ids = [
        "groq",
        "openai",
        "gemini",
        "openrouter",
        "deepseek",
        "mistral",
        "cerebras",
        "custom_cloud",
        "local_ollama",
        "local_lm_studio",
        "local_llama_server",
        "custom_local",
    ];
    for id in expected_ids {
        assert!(
            preset_by_id(id).is_some(),
            "missing LLM preset '{id}' from catalog (len={})",
            presets.len()
        );
    }
    let ollama = preset_by_id("local_ollama").unwrap();
    assert_eq!(ollama.base_url, "http://localhost:11434/v1");
    assert!(ollama.is_local);
    let lm = preset_by_id("local_lm_studio").unwrap();
    assert_eq!(lm.base_url, "http://localhost:1234/v1");
    assert!(lm.is_local);
    let llama = preset_by_id("local_llama_server").unwrap();
    assert_eq!(llama.base_url, "http://localhost:8080/v1");
    assert!(llama.is_local);
}

#[tokio::test]
async fn openai_compat_format_translate_truncation_and_local_optional_key() {
    let (base, cap, handle) = spawn_mock_llm(vec![
        (
            200,
            r#"{"choices":[{"message":{"content":"Formatted output."},"finish_reason":"stop"}]}"#,
        ),
        (
            200,
            r#"{"choices":[{"message":{"content":"Hello world."},"finish_reason":"stop"}]}"#,
        ),
        (
            200,
            r#"{"choices":[{"message":{"content":"Truncated..."},"finish_reason":"length"}]}"#,
        ),
        (
            200,
            r#"{"choices":[{"message":{"content":"   "},"finish_reason":"stop"}]}"#,
        ),
    ]);

    let llm = LlmFactory::openai_compatible(OpenAiCompatLlmConfig {
        provider_id: "local_ollama".to_string(),
        base_url: base,
        api_key: String::new(),
        model: "qwen2.5:3b".to_string(),
        temperature: 0.0,
        max_tokens: 512,
        request_timeout: Duration::from_secs(30),
        is_local: true,
    })
    .unwrap();
    assert_eq!(llm.name(), "openai_compat_local");

    let formatted = llm
        .format("um halo dunia", &LlmMode::Dictation, "id")
        .await
        .unwrap();
    assert_eq!(formatted, "Formatted output.");

    let translated = llm.translate("halo dunia", "id", "en").await.unwrap();
    assert_eq!(translated, "Hello world.");

    // Truncated response (finish_reason == "length") must fail.
    let trunc_err = llm
        .format("long text", &LlmMode::Dictation, "en")
        .await
        .unwrap_err();
    assert_eq!(trunc_err.code, ErrorCode::LlmApiError);

    // Empty content must fail.
    let empty_err = llm
        .format("short text", &LlmMode::Dictation, "en")
        .await
        .unwrap_err();
    assert_eq!(empty_err.code, ErrorCode::LlmApiError);

    handle.join().unwrap();
    let reqs = cap.lock().unwrap();
    assert_eq!(reqs.len(), 4);
    assert_eq!(reqs[0].target, "/chat/completions");
    assert!(
        reqs[0].header("authorization").is_none(),
        "local loopback without key must omit Authorization header"
    );
    assert!(
        !reqs[1].body.contains("Do NOT translate"),
        "translate payload must never contain 'Do NOT translate': {}",
        reqs[1].body
    );
    assert!(reqs[1].body.contains("Indonesian"));
    assert!(reqs[1].body.contains("English"));
}

#[tokio::test]
async fn openai_compat_fetch_models_test_connection_and_ssrf_guard() {
    let ssrf_err = OpenAiCompatibleLlm::new(OpenAiCompatLlmConfig {
        base_url: "http://evil.example.com/v1".to_string(),
        ..Default::default()
    })
    .err()
    .expect("must reject non-loopback http base URL");
    assert_eq!(ssrf_err.code, ErrorCode::InvalidInput);

    let (base, cap, handle) = spawn_mock_llm(vec![
        (
            200,
            r#"{"data":[{"id":"qwen2.5:3b"},{"id":"llama3.2:latest"},{"id":"qwen2.5:3b"}]}"#,
        ),
        (
            200,
            r#"{"choices":[{"message":{"content":"OK"},"finish_reason":"stop"}]}"#,
        ),
    ]);

    let models = OpenAiCompatibleLlm::fetch_models(&base, "sk-k", false)
        .await
        .unwrap();
    assert_eq!(models, vec!["llama3.2:latest", "qwen2.5:3b"]);

    OpenAiCompatibleLlm::test_connection(&OpenAiCompatLlmConfig {
        provider_id: "openai".to_string(),
        base_url: base,
        api_key: "sk-k".to_string(),
        model: "gpt-4o-mini".to_string(),
        is_local: false,
        ..Default::default()
    })
    .await
    .unwrap();

    handle.join().unwrap();
    let reqs = cap.lock().unwrap();
    assert_eq!(reqs[0].method, "GET");
    assert_eq!(reqs[0].target, "/models");
    assert_eq!(reqs[0].header("authorization"), Some("Bearer sk-k"));
    assert_eq!(reqs[1].method, "POST");
    assert_eq!(reqs[1].target, "/chat/completions");
}

#[tokio::test]
async fn anthropic_messages_headers_concatenation_truncation_and_models() {
    let (base, cap, handle) = spawn_mock_llm(vec![
        (
            200,
            r#"{"content":[{"type":"text","text":"Hello "},{"type":"text","text":"Claude."}],"stop_reason":"end_turn"}"#,
        ),
        (
            200,
            r#"{"content":[{"type":"text","text":"Cut off"}],"stop_reason":"max_tokens"}"#,
        ),
        (
            200,
            r#"{"data":[{"id":"claude-haiku-4-5"},{"id":"claude-sonnet-4-5"}]}"#,
        ),
        (
            200,
            r#"{"content":[{"type":"text","text":"OK"}],"stop_reason":"end_turn"}"#,
        ),
    ]);

    let cfg = AnthropicLlmConfig {
        api_key: "sk-ant-test".to_string(),
        model: "claude-haiku-4-5".to_string(),
        max_tokens: 512,
        request_timeout: Duration::from_secs(30),
    };
    let llm = AnthropicLlm::with_base_url(cfg.clone(), base.clone()).unwrap();
    assert_eq!(llm.name(), "anthropic");

    let out = llm
        .format("hello claude", &LlmMode::Dictation, "en")
        .await
        .unwrap();
    assert_eq!(out, "Hello Claude.");

    let trunc_err = llm
        .format("very long text", &LlmMode::Dictation, "en")
        .await
        .unwrap_err();
    assert_eq!(trunc_err.code, ErrorCode::LlmApiError);

    let models = AnthropicLlm::fetch_models("sk-ant-test", Some(&base))
        .await
        .unwrap();
    assert_eq!(models, vec!["claude-haiku-4-5", "claude-sonnet-4-5"]);

    AnthropicLlm::test_connection(&cfg, Some(&base))
        .await
        .unwrap();

    handle.join().unwrap();
    let reqs = cap.lock().unwrap();
    assert_eq!(reqs.len(), 4);
    assert_eq!(reqs[0].method, "POST");
    assert_eq!(reqs[0].target, "/v1/messages");
    assert_eq!(reqs[0].header("x-api-key"), Some("sk-ant-test"));
    assert_eq!(reqs[0].header("anthropic-version"), Some(ANTHROPIC_VERSION));
    assert_eq!(reqs[2].method, "GET");
    assert_eq!(reqs[2].target, "/v1/models");
    assert_eq!(reqs[2].header("x-api-key"), Some("sk-ant-test"));
    assert_eq!(reqs[2].header("anthropic-version"), Some(ANTHROPIC_VERSION));
}
