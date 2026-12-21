//! Mandor-owned contract tests for v0.10.0 U3.2:
//! - Segment timestamp parsing across Groq, ElevenLabs, Deepgram, OpenAI/Custom, and whisper.cpp

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;

use crate::stt::deepgram_stt::DeepgramSttEngine;
use crate::stt::elevenlabs_stt::ElevenLabsSttEngine;
use crate::stt::groq_stt::parse_groq_response;
use crate::stt::openai_stt::OpenAiSttEngine;
use crate::stt::whisper_cpp::WhisperCppEngine;
use crate::stt::{
    DeepgramSttConfig, ElevenLabsSttConfig, OpenAiSttConfig, SttConfig, SttEngine,
    TranscriptSegment, WhisperCppConfig,
};

#[derive(Debug, Clone)]
struct CapturedRequest {
    target: String,
    body: Vec<u8>,
}

impl CapturedRequest {
    fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

fn read_http_request(stream: &mut std::net::TcpStream) -> CapturedRequest {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let mut header_end = None;
    let mut content_len = 0usize;

    loop {
        let n = stream.read(&mut chunk).unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if header_end.is_none() {
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let head = String::from_utf8_lossy(&buf[..pos]);
                for line in head.lines().skip(1) {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("content-length") {
                            content_len = v.trim().parse().unwrap_or(0);
                        }
                    }
                }
            }
        }
        if let Some(end) = header_end {
            if buf.len() >= end + content_len {
                break;
            }
        }
    }

    let end = header_end.unwrap_or(buf.len());
    let head = String::from_utf8_lossy(&buf[..end.saturating_sub(4)]);
    let target = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("")
        .to_string();
    let body = if end <= buf.len() {
        buf[end..].to_vec()
    } else {
        Vec::new()
    };
    CapturedRequest { target, body }
}

fn spawn_mock_server(
    expected_requests: usize,
    response_body: &str,
) -> (
    String,
    Arc<Mutex<Vec<CapturedRequest>>>,
    thread::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = Arc::new(Mutex::new(Vec::new()));
    let cap_clone = Arc::clone(&captured);
    let body = response_body.to_string();

    let handle = thread::spawn(move || {
        for _ in 0..expected_requests {
            let (mut stream, _) = listener.accept().unwrap();
            let req = read_http_request(&mut stream);
            cap_clone.lock().unwrap().push(req);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });

    (
        format!("http://127.0.0.1:{}", addr.port()),
        captured,
        handle,
    )
}

#[test]
fn groq_parses_verbose_json_segments_and_skips_blank_ones() {
    let body = r#"{
        "text": "Welcome everyone. Let us begin.",
        "language": "english",
        "duration": 4.25,
        "segments": [
            { "start": 0.0, "end": 1.85, "text": " Welcome everyone.", "avg_logprob": -0.2 },
            { "start": 1.85, "end": 2.0, "text": "   ", "avg_logprob": -0.3 },
            { "start": 2.1, "end": 4.25, "text": " Let us begin. ", "avg_logprob": -0.25 }
        ]
    }"#;
    let cfg = SttConfig {
        language: "en".to_string(),
        include_timestamps: true,
        ..Default::default()
    };

    let res = parse_groq_response(body, &cfg).unwrap();
    assert_eq!(res.segments.len(), 2);
    assert_eq!(
        res.segments[0],
        TranscriptSegment {
            start_ms: 0,
            end_ms: 1850,
            text: "Welcome everyone.".to_string(),
            raw_text: None,
            speaker: None,
        }
    );
    assert_eq!(
        res.segments[1],
        TranscriptSegment {
            start_ms: 2100,
            end_ms: 4250,
            text: "Let us begin.".to_string(),
            raw_text: None,
            speaker: None,
        }
    );
}

#[tokio::test]
async fn elevenlabs_requests_word_granularity_and_groups_words_into_segments() {
    let resp = r#"{
        "language_code": "eng",
        "language_probability": 0.96,
        "text": "Hello world. Next topic after pause. Speaker two replies",
        "words": [
            { "text": "Hello", "start": 0.0, "end": 0.4, "type": "word", "speaker_id": "speaker_0" },
            { "text": " ", "start": 0.4, "end": 0.45, "type": "spacing", "speaker_id": "speaker_0" },
            { "text": "world.", "start": 0.45, "end": 0.9, "type": "word", "speaker_id": "speaker_0" },
            { "text": "[laughter]", "start": 0.95, "end": 1.1, "type": "audio_event", "speaker_id": "speaker_0" },
            { "text": "Next", "start": 1.2, "end": 1.5, "type": "word", "speaker_id": "speaker_0" },
            { "text": "topic", "start": 1.55, "end": 1.9, "type": "word", "speaker_id": "speaker_0" },
            { "text": "after", "start": 3.4, "end": 3.7, "type": "word", "speaker_id": "speaker_0" },
            { "text": "pause", "start": 3.75, "end": 4.1, "type": "word", "speaker_id": "speaker_0" },
            { "text": "Speaker", "start": 4.2, "end": 4.5, "type": "word", "speaker_id": "speaker_1" },
            { "text": "two", "start": 4.55, "end": 4.8, "type": "word", "speaker_id": "speaker_1" }
        ]
    }"#;
    let (base_url, captured, handle) = spawn_mock_server(1, resp);
    let engine = ElevenLabsSttEngine::with_base_url(
        ElevenLabsSttConfig {
            api_key: "xi-key".to_string(),
            model: "scribe_v2".to_string(),
        },
        base_url,
    )
    .unwrap();
    let cfg = SttConfig {
        language: "en".to_string(),
        include_timestamps: true,
        ..Default::default()
    };

    let res = engine.transcribe(&[0.0; 16_000], &cfg).await.unwrap();
    handle.join().unwrap();

    let body = captured.lock().unwrap()[0].body_text();
    assert!(
        body.contains("name=\"timestamps_granularity\"") && body.contains("word"),
        "ElevenLabs must request word timestamps when include_timestamps=true"
    );

    // Expect 4 segments: sentence end '.', >=1200ms pause gap (1.9 -> 3.4), and speaker change.
    assert_eq!(res.segments.len(), 4, "got segments: {:?}", res.segments);
    assert_eq!(res.segments[0].text, "Hello world.");
    assert_eq!((res.segments[0].start_ms, res.segments[0].end_ms), (0, 900));
    assert_eq!(res.segments[0].speaker.as_deref(), Some("speaker_0"));

    assert_eq!(res.segments[1].text, "Next topic");
    assert_eq!(
        (res.segments[1].start_ms, res.segments[1].end_ms),
        (1200, 1900)
    );

    assert_eq!(res.segments[2].text, "after pause");
    assert_eq!(
        (res.segments[2].start_ms, res.segments[2].end_ms),
        (3400, 4100)
    );

    assert_eq!(res.segments[3].text, "Speaker two");
    assert_eq!(
        (res.segments[3].start_ms, res.segments[3].end_ms),
        (4200, 4800)
    );
    assert_eq!(res.segments[3].speaker.as_deref(), Some("speaker_1"));
}

#[tokio::test]
async fn deepgram_requests_utterances_and_parses_segments_with_speaker() {
    let resp = r#"{
        "metadata": { "duration": 5.5 },
        "results": {
            "channels": [{
                "detected_language": "en",
                "alternatives": [{ "transcript": "First sentence. Second sentence.", "confidence": 0.94 }]
            }],
            "utterances": [
                { "start": 0.1, "end": 2.3, "transcript": "First sentence.", "speaker": 0 },
                { "start": 2.5, "end": 5.4, "transcript": "Second sentence.", "speaker": 1 }
            ]
        }
    }"#;
    let (base_url, captured, handle) = spawn_mock_server(1, resp);
    let engine = DeepgramSttEngine::with_base_url(
        DeepgramSttConfig {
            api_key: "dg-key".to_string(),
            model: "nova-3".to_string(),
        },
        base_url,
    )
    .unwrap();
    let cfg = SttConfig {
        language: "en".to_string(),
        include_timestamps: true,
        ..Default::default()
    };

    let res = engine.transcribe(&[0.0; 16_000], &cfg).await.unwrap();
    handle.join().unwrap();

    let target = &captured.lock().unwrap()[0].target;
    assert!(
        target.contains("utterances=true"),
        "Deepgram must append utterances=true when include_timestamps=true, got {target}"
    );
    assert_eq!(res.segments.len(), 2);
    assert_eq!(res.segments[0].start_ms, 100);
    assert_eq!(res.segments[0].end_ms, 2300);
    assert_eq!(res.segments[0].text, "First sentence.");
    assert!(res.segments[0].speaker.is_some());
    assert_eq!(res.segments[1].start_ms, 2500);
    assert_eq!(res.segments[1].end_ms, 5400);
    assert_eq!(res.segments[1].text, "Second sentence.");
    assert_ne!(res.segments[0].speaker, res.segments[1].speaker);
}

#[tokio::test]
async fn openai_whisper1_parses_segments_and_gpt4o_keeps_json_guard() {
    let whisper_resp = r#"{
        "text": "Good morning team.",
        "language": "english",
        "duration": 2.4,
        "segments": [
            { "start": 0.2, "end": 2.4, "text": " Good morning team." }
        ]
    }"#;
    let (base_w, cap_w, hw) = spawn_mock_server(1, whisper_resp);
    let whisper = OpenAiSttEngine::new(OpenAiSttConfig {
        api_key: "sk-test".to_string(),
        model: "whisper-1".to_string(),
        base_url: base_w,
        is_custom: false,
    })
    .unwrap();
    let cfg = SttConfig {
        language: "en".to_string(),
        include_timestamps: true,
        ..Default::default()
    };
    let res = whisper.transcribe(&[0.0; 16_000], &cfg).await.unwrap();
    hw.join().unwrap();

    assert!(cap_w.lock().unwrap()[0]
        .body_text()
        .contains("verbose_json"));
    assert_eq!(res.segments.len(), 1);
    assert_eq!(res.segments[0].start_ms, 200);
    assert_eq!(res.segments[0].end_ms, 2400);
    assert_eq!(res.segments[0].text, "Good morning team.");

    // gpt-4o-mini-transcribe must still send response_format=json (never verbose_json) even when include_timestamps=true.
    let (base_4o, cap_4o, h4o) = spawn_mock_server(1, r#"{"text":"No segments here."}"#);
    let gpt4o = OpenAiSttEngine::new(OpenAiSttConfig {
        api_key: "sk-test".to_string(),
        model: "gpt-4o-mini-transcribe".to_string(),
        base_url: base_4o,
        is_custom: false,
    })
    .unwrap();
    let res_4o = gpt4o.transcribe(&[0.0; 16_000], &cfg).await.unwrap();
    h4o.join().unwrap();

    let body_4o = cap_4o.lock().unwrap()[0].body_text();
    assert!(!body_4o.contains("verbose_json"));
    assert!(body_4o.contains("json"));
    assert!(res_4o.segments.is_empty());
}

#[cfg(windows)]
fn fake_whisper_json_cli(dir: &Path) -> PathBuf {
    let path = dir.join("fake-whisper-json.cmd");
    std::fs::write(
        &path,
        r#"@echo off
set out=
set has_oj=0
:loop
if "%~1"=="" goto done
if "%~1"=="-of" (
  set out=%~2
  shift
)
if "%~1"=="-oj" (
  set has_oj=1
)
shift
goto loop
:done
if "%has_oj%"=="1" (
  echo {"transcription":[{"offsets":{"from":0,"to":1450},"timestamps":{"from":"00:00:00,000","to":"00:00:01,450"},"text":" Hello offline."},{"timestamps":{"from":"00:00:02,000","to":"00:00:03,750"},"text":" Second line."}]} > "%out%.json"
)
echo Hello offline. Second line. > "%out%.txt"
exit /b 0
"#,
    )
    .unwrap();
    path
}

#[cfg(unix)]
fn fake_whisper_json_cli(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let path = dir.join("fake-whisper-json");
    std::fs::write(
        &path,
        r#"#!/bin/sh
out=""
has_oj=0
while [ "$#" -gt 0 ]; do
  if [ "$1" = "-of" ]; then
    out="$2"
    shift
  elif [ "$1" = "-oj" ]; then
    has_oj=1
  fi
  shift
done
if [ "$has_oj" = "1" ]; then
  printf '{"transcription":[{"offsets":{"from":0,"to":1450},"timestamps":{"from":"00:00:00,000","to":"00:00:01,450"},"text":" Hello offline."},{"timestamps":{"from":"00:00:02,000","to":"00:00:03,750"},"text":" Second line."}]}\n' > "$out.json"
fi
printf "Hello offline. Second line.\n" > "$out.txt"
"#,
    )
    .unwrap();
    let mut perms = std::fs::metadata(&path).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&path, perms).unwrap();
    path
}

#[tokio::test]
async fn whisper_cpp_passes_oj_flag_and_parses_json_segments() {
    let dir = std::env::temp_dir().join(format!("voxitype_u32_wcpp_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let model = dir.join("model.bin");
    std::fs::write(&model, "dummy").unwrap();
    let cli = fake_whisper_json_cli(&dir);

    let engine = WhisperCppEngine::new(WhisperCppConfig {
        binary_path: cli.to_string_lossy().into_owned(),
        model_path: model.to_string_lossy().into_owned(),
        threads: 1,
    });
    let cfg = SttConfig {
        language: "en".to_string(),
        include_timestamps: true,
        ..Default::default()
    };

    let res = engine.transcribe(&[0.0; 16_000], &cfg).await.unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(res.text, "Hello offline. Second line.");
    assert_eq!(res.segments.len(), 2);
    assert_eq!(
        (res.segments[0].start_ms, res.segments[0].end_ms),
        (0, 1450)
    );
    assert_eq!(res.segments[0].text, "Hello offline.");
    // Second segment omits `offsets`, verifying `timestamps` ("HH:MM:SS,mmm") fallback parsing.
    assert_eq!(
        (res.segments[1].start_ms, res.segments[1].end_ms),
        (2000, 3750)
    );
    assert_eq!(res.segments[1].text, "Second line.");
}
