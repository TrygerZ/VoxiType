//! Mandor-owned contract tests for v0.9.0 U2.3:
//! - ElevenLabs Scribe STT adapter (xi-api-key, multipart, keyterms, single request)
//! - Deepgram Nova STT adapter (Token auth, Nova-3 keyterm vs Nova-2 keywords:2, single request)
//! - OpenAI Audio & Custom OpenAI-compatible STT adapter (response_format guard, SSRF check, single request)

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

use crate::error::ErrorCode;
use crate::stt::deepgram_stt::DeepgramSttEngine;
use crate::stt::elevenlabs_stt::ElevenLabsSttEngine;
use crate::stt::openai_stt::OpenAiSttEngine;
use crate::stt::{
    DeepgramSttConfig, ElevenLabsSttConfig, OpenAiSttConfig, SttConfig, SttEngine, SttFactory,
};

#[derive(Debug, Clone)]
struct CapturedRequest {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl CapturedRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

fn spawn_mock_server(
    expected_requests: usize,
    status: u16,
    response_body: &'static str,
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
        for _ in 0..expected_requests {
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
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response_body}",
                response_body.len()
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
        body,
    }
}

#[tokio::test]
async fn elevenlabs_sends_xi_api_key_multipart_keyterms_and_makes_single_request() {
    let (base_url, captured, handle) = spawn_mock_server(
        1,
        200,
        r#"{"language_code":"id","language_probability":0.52,"text":"halo VoxiType"}"#,
    );
    let engine = ElevenLabsSttEngine::with_base_url(
        ElevenLabsSttConfig {
            api_key: "xi-test-key".to_string(),
            model: "scribe_v2".to_string(),
        },
        base_url,
    )
    .unwrap();

    let cfg = SttConfig {
        language: "auto".to_string(),
        initial_prompt: None,
        hotwords: vec!["VoxiType".to_string(), "Tauri".to_string()],
        temperature: 0.0,
        include_timestamps: false,
    };
    let result = engine.transcribe(&[0.0; 16_000], &cfg).await.unwrap();
    handle.join().unwrap();

    assert_eq!(result.text, "halo VoxiType");
    assert_eq!(result.language, "id");
    assert_eq!(result.duration_ms, 1000);
    assert_eq!(engine.name(), "elevenlabs_scribe");

    let reqs = captured.lock().unwrap();
    assert_eq!(
        reqs.len(),
        1,
        "ElevenLabs must never run Groq's 2-pass verification"
    );
    assert_eq!(reqs[0].method, "POST");
    assert_eq!(reqs[0].target, "/v1/speech-to-text");
    assert_eq!(reqs[0].header("xi-api-key"), Some("xi-test-key"));
    let body = reqs[0].body_text();
    assert!(body.contains("name=\"model_id\""));
    assert!(body.contains("scribe_v2"));
    assert!(body.contains("name=\"keyterms\""));
    assert!(body.contains("VoxiType"));
    assert!(body.contains("Tauri"));
    assert!(
        !body.contains("name=\"language_code\""),
        "language_code should be omitted on auto"
    );
}

#[tokio::test]
async fn deepgram_nova3_uses_keyterm_and_nova2_uses_keywords_weight_with_single_request() {
    let resp = r#"{"results":{"channels":[{"detected_language":"id","alternatives":[{"transcript":"halo dunia","confidence":0.45}]}]}}"#;

    // Nova-3: repeated keyterm=<plain> (no :weight)
    let (base3, cap3, h3) = spawn_mock_server(1, 200, resp);
    let dg3 = DeepgramSttEngine::with_base_url(
        DeepgramSttConfig {
            api_key: "dg-key-3".to_string(),
            model: "nova-3".to_string(),
        },
        base3,
    )
    .unwrap();
    let cfg = SttConfig {
        language: "auto".to_string(),
        initial_prompt: None,
        hotwords: vec!["VoxiType".to_string(), "Rust".to_string()],
        temperature: 0.0,
        include_timestamps: false,
    };
    let res3 = dg3.transcribe(&[0.0; 16_000], &cfg).await.unwrap();
    h3.join().unwrap();

    assert_eq!(res3.text, "halo dunia");
    assert_eq!(res3.language, "id");
    assert_eq!(dg3.name(), "deepgram_nova");
    let reqs3 = cap3.lock().unwrap();
    assert_eq!(
        reqs3.len(),
        1,
        "Deepgram must never run Groq's 2-pass verification"
    );
    assert_eq!(reqs3[0].header("authorization"), Some("Token dg-key-3"));
    assert!(reqs3[0].target.starts_with("/v1/listen?"));
    assert!(reqs3[0].target.contains("model=nova-3"));
    assert!(reqs3[0].target.contains("detect_language=true"));
    assert!(reqs3[0].target.contains("keyterm=VoxiType"));
    assert!(!reqs3[0].target.contains("keywords="));
    assert!(!reqs3[0].target.contains("VoxiType%3A2"));
    assert!(!reqs3[0].target.contains("VoxiType:2"));

    // Nova-2: repeated keywords=<term>:2
    let (base2, cap2, h2) = spawn_mock_server(1, 200, resp);
    let dg2 = DeepgramSttEngine::with_base_url(
        DeepgramSttConfig {
            api_key: "dg-key-2".to_string(),
            model: "nova-2".to_string(),
        },
        base2,
    )
    .unwrap();
    let cfg_en = SttConfig {
        language: "en".to_string(),
        initial_prompt: None,
        hotwords: vec!["VoxiType".to_string()],
        temperature: 0.0,
        include_timestamps: false,
    };
    let _ = dg2.transcribe(&[0.0; 16_000], &cfg_en).await.unwrap();
    h2.join().unwrap();

    let reqs2 = cap2.lock().unwrap();
    assert_eq!(reqs2.len(), 1);
    assert!(reqs2[0].target.contains("model=nova-2"));
    assert!(reqs2[0].target.contains("language=en"));
    assert!(!reqs2[0].target.contains("detect_language=true"));
    assert!(
        reqs2[0].target.contains("keywords=VoxiType%3A2")
            || reqs2[0].target.contains("keywords=VoxiType:2"),
        "expected nova-2 keywords boost, got target: {}",
        reqs2[0].target
    );
}

#[tokio::test]
async fn openai_uses_json_for_gpt4o_transcribe_and_verbose_json_for_whisper1() {
    // gpt-4o-mini-transcribe MUST use response_format=json
    let (base1, cap1, h1) = spawn_mock_server(1, 200, r#"{"text":"hello openai"}"#);
    let oai_gpt4o = OpenAiSttEngine::new(OpenAiSttConfig {
        api_key: "sk-test-1".to_string(),
        model: "gpt-4o-mini-transcribe".to_string(),
        base_url: base1,
        is_custom: false,
    })
    .unwrap();
    let res1 = oai_gpt4o
        .transcribe(&[0.0; 16_000], &SttConfig::default())
        .await
        .unwrap();
    h1.join().unwrap();

    assert_eq!(res1.text, "hello openai");
    assert_eq!(oai_gpt4o.name(), "openai_audio");
    let reqs1 = cap1.lock().unwrap();
    assert_eq!(reqs1.len(), 1);
    assert_eq!(reqs1[0].target, "/audio/transcriptions");
    assert_eq!(reqs1[0].header("authorization"), Some("Bearer sk-test-1"));
    let body1 = reqs1[0].body_text();
    assert!(body1.contains("name=\"response_format\""));
    assert!(
        !body1.contains("verbose_json"),
        "gpt-4o-mini-transcribe must not send verbose_json"
    );

    // whisper-1 sends response_format=verbose_json
    let (base2, cap2, h2) = spawn_mock_server(
        1,
        200,
        r#"{"text":"hello whisper","language":"english","duration":1.5}"#,
    );
    let oai_whisper = OpenAiSttEngine::new(OpenAiSttConfig {
        api_key: "sk-test-2".to_string(),
        model: "whisper-1".to_string(),
        base_url: base2,
        is_custom: false,
    })
    .unwrap();
    let res2 = oai_whisper
        .transcribe(&[0.0; 16_000], &SttConfig::default())
        .await
        .unwrap();
    h2.join().unwrap();

    assert_eq!(res2.text, "hello whisper");
    assert_eq!(res2.language, "en");
    assert_eq!(res2.duration_ms, 1500);
    let reqs2 = cap2.lock().unwrap();
    assert_eq!(reqs2.len(), 1);
    assert!(reqs2[0].body_text().contains("verbose_json"));
}

#[tokio::test]
async fn custom_openai_allows_optional_key_and_rejects_ssrf_base_url() {
    // Reject non-loopback http:// base URL
    let ssrf_err = OpenAiSttEngine::new(OpenAiSttConfig {
        api_key: String::new(),
        model: "whisper-1".to_string(),
        base_url: "http://evil.example.com/v1".to_string(),
        is_custom: true,
    })
    .err()
    .expect("must reject non-loopback http URL");
    assert_eq!(ssrf_err.code, ErrorCode::InvalidInput);

    // Loopback custom endpoint without API key omits Authorization header
    let (base, cap, h) = spawn_mock_server(1, 200, r#"{"text":"local custom stt"}"#);
    let engine = SttFactory::openai(OpenAiSttConfig {
        api_key: String::new(),
        model: "whisper-large-v3".to_string(),
        base_url: base,
        is_custom: true,
    })
    .unwrap();
    let res = engine
        .transcribe(&[0.0; 16_000], &SttConfig::default())
        .await
        .unwrap();
    h.join().unwrap();

    assert_eq!(res.text, "local custom stt");
    assert_eq!(engine.name(), "custom_openai_stt");
    let reqs = cap.lock().unwrap();
    assert_eq!(reqs.len(), 1);
    assert!(reqs[0].header("authorization").is_none());
}

#[tokio::test]
async fn provider_test_connections_hit_expected_endpoints() {
    let (el_base, el_cap, el_h) = spawn_mock_server(1, 200, r#"{"subscription":{}}"#);
    ElevenLabsSttEngine::test_connection("xi-k", Some(&el_base))
        .await
        .unwrap();
    el_h.join().unwrap();
    let el_reqs = el_cap.lock().unwrap();
    assert_eq!(el_reqs[0].method, "GET");
    assert_eq!(el_reqs[0].target, "/v1/user");
    assert_eq!(el_reqs[0].header("xi-api-key"), Some("xi-k"));

    let (dg_base, dg_cap, dg_h) = spawn_mock_server(1, 200, r#"{"projects":[]}"#);
    DeepgramSttEngine::test_connection("dg-k", Some(&dg_base))
        .await
        .unwrap();
    dg_h.join().unwrap();
    let dg_reqs = dg_cap.lock().unwrap();
    assert_eq!(dg_reqs[0].method, "GET");
    assert_eq!(dg_reqs[0].target, "/v1/projects");
    assert_eq!(dg_reqs[0].header("authorization"), Some("Token dg-k"));

    let (oai_base, oai_cap, oai_h) = spawn_mock_server(1, 200, r#"{"data":[]}"#);
    OpenAiSttEngine::test_connection("sk-k", &oai_base, false)
        .await
        .unwrap();
    oai_h.join().unwrap();
    let oai_reqs = oai_cap.lock().unwrap();
    assert_eq!(oai_reqs[0].method, "GET");
    assert_eq!(oai_reqs[0].target, "/models");
    assert_eq!(oai_reqs[0].header("authorization"), Some("Bearer sk-k"));
}
