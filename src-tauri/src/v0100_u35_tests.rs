//! Mandor-owned contract tests for v0.10.0 U3.5:
//! - Custom mode resolution & dangling fallback (`resolve_llm_mode`, `active_mode_from_settings`)
//! - `test_custom_mode_prompt_inner` explicit error on Off/RuleBased and no silent fallback (AC-5.2)
//! - DB-backed custom mode reference validation for `active_mode` & `per_app_modes`
//! - Dictation history segment persistence without timestamp prefix injection (AC-4.2)
//! - File transcription request/export rich multi-format wiring

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

use crate::commands::file_transcription::{
    export_transcripts_blocking, FileTranscriptionRequest, TranscriptExport,
    PICKER_KIND_EXPORT_DIRECTORY,
};
use crate::commands::misc::remember_picker_paths;
use crate::commands::runtime::{
    active_mode_from_settings, build_dictation_history_entry, resolve_llm_mode, SettingsSnapshot,
};
use crate::commands::settings::validate_custom_mode_ref;
use crate::commands::test_custom_mode_prompt_inner;
use crate::error::ErrorCode;
use crate::export::ExportFormat;
use crate::injection::{InjectResult, InjectStrategy};
use crate::llm::LlmMode;
use crate::pipeline::batch::BatchOutcome;
use crate::storage::{
    format_custom_mode_id, CustomModeInput, CustomModeRepository, PerAppMode, PerAppModeRepository,
    SettingsManager,
};
use crate::stt::{TranscriptSegment, TranscriptionResult};
use crate::AppStateInner;

fn temp_state(tag: &str) -> (AppStateInner, PathBuf) {
    let dir = std::env::temp_dir().join(format!("voxitype_u35_{tag}_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let state = AppStateInner::new(dir.clone(), dir.clone()).unwrap();
    (state, dir)
}

fn spawn_chat_mock(
    status_line: &str,
    response_body: &str,
) -> (String, Arc<Mutex<Vec<String>>>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = Arc::new(Mutex::new(Vec::new()));
    let cap_clone = Arc::clone(&captured);
    let status = status_line.to_string();
    let body = response_body.to_string();

    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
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
        let req_body = String::from_utf8_lossy(&buf[end..]).into_owned();
        cap_clone.lock().unwrap().push(req_body);
        let resp = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(resp.as_bytes());
    });

    (
        format!("http://127.0.0.1:{}/v1", addr.port()),
        captured,
        handle,
    )
}

#[test]
fn resolve_llm_mode_loads_saved_custom_mode_and_falls_back_on_missing() {
    let (state, dir) = temp_state("resolve");
    let repo = CustomModeRepository::new(&state.db);
    let mode = repo
        .create(&CustomModeInput {
            name: "Meeting Notes".to_string(),
            prompt: "Extract action items and decisions.".to_string(),
            icon: "file-text".to_string(),
            default_language: Some("en".to_string()),
        })
        .unwrap();
    let mode_ref = format_custom_mode_id(&mode.id);

    let resolved = resolve_llm_mode(&state.db, &mode_ref);
    assert_eq!(resolved.id, mode_ref);
    assert_eq!(
        resolved.llm_mode,
        LlmMode::Custom("Extract action items and decisions.".to_string())
    );
    assert_eq!(resolved.default_language.as_deref(), Some("en"));

    // Dangling custom mode falls back safely to Dictation.
    let missing = resolve_llm_mode(&state.db, "custom:deleted-id-123");
    assert_eq!(missing.id, "dictation");
    assert_eq!(missing.llm_mode, LlmMode::Dictation);
    assert_eq!(missing.default_language, None);

    // Per-app mode and global active_mode both resolve saved custom mode prompts.
    PerAppModeRepository::new(&state.db)
        .upsert(&PerAppMode {
            id: 0,
            app_process_name: "code".to_string(),
            app_display_name: Some("VS Code".to_string()),
            mode_id: mode_ref.clone(),
        })
        .unwrap();
    let settings = SettingsManager::new(&state.db);
    settings.set("per_app_mode", &true).unwrap();
    settings.set("active_mode", &"dictation").unwrap();
    let snap = SettingsSnapshot::load(&state.db).unwrap();
    assert_eq!(
        active_mode_from_settings(&state.db, &snap, Some("code.exe")),
        LlmMode::Custom("Extract action items and decisions.".to_string())
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn validate_custom_mode_ref_checks_db_existence() {
    let (state, dir) = temp_state("validate_ref");
    assert!(validate_custom_mode_ref(&state.db, "active_mode", "dictation").is_ok());
    assert!(validate_custom_mode_ref(&state.db, "active_mode", "email").is_ok());
    assert_eq!(
        validate_custom_mode_ref(&state.db, "active_mode", "file")
            .unwrap_err()
            .code,
        ErrorCode::InvalidInput
    );
    assert_eq!(
        validate_custom_mode_ref(&state.db, "active_mode", "custom:nonexistent")
            .unwrap_err()
            .code,
        ErrorCode::InvalidInput
    );

    let created = CustomModeRepository::new(&state.db)
        .create(&CustomModeInput {
            name: "Standup".to_string(),
            prompt: "Format standup notes.".to_string(),
            icon: "list".to_string(),
            default_language: None,
        })
        .unwrap();
    let mode_ref = format_custom_mode_id(&created.id);
    assert!(validate_custom_mode_ref(&state.db, "active_mode", &mode_ref).is_ok());

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_custom_mode_prompt_rejects_off_and_rule_based_and_uses_active_llm_without_fallback() {
    let (state, dir) = temp_state("test_prompt");
    let settings = SettingsManager::new(&state.db);

    // AC-5.2: Off returns explicit error.
    settings.set("llm_engine", &"off").unwrap();
    let err_off = test_custom_mode_prompt_inner(&state, "Make bullets.", "hello world", "en")
        .await
        .unwrap_err();
    assert_eq!(err_off.code, ErrorCode::InvalidInput);

    // AC-5.2: Rule-based returns explicit error (no silent rule-based fallback).
    settings.set("llm_engine", &"rule_based").unwrap();
    let err_rb = test_custom_mode_prompt_inner(&state, "Make bullets.", "hello world", "en")
        .await
        .unwrap_err();
    assert_eq!(err_rb.code, ErrorCode::InvalidInput);

    // Active OpenAI-compatible LLM executes prompt directly under BASE_INSTRUCTION_CORE.
    let ok_json = r#"{"choices":[{"message":{"content":"- Ship v0.10.0 on Tuesday"},"finish_reason":"stop"}]}"#;
    let (base_ok, cap_ok, h_ok) = spawn_chat_mock("200 OK", ok_json);
    settings.set("llm_engine", &"openai_compatible").unwrap();
    settings.set("llm_provider", &"custom_local").unwrap();
    settings.set("llm_base_url", &base_ok).unwrap();
    settings.set("llm_model", &"local-test-model").unwrap();

    let formatted = test_custom_mode_prompt_inner(
        &state,
        "Turn into concise action bullets.",
        "so yeah ship v0.10.0 on tuesday",
        "en",
    )
    .await
    .unwrap();
    h_ok.join().unwrap();

    assert_eq!(formatted, "- Ship v0.10.0 on Tuesday");
    let req_body = &cap_ok.lock().unwrap()[0];
    assert!(req_body.contains("Turn into concise action bullets."));
    assert!(req_body.contains("pure text formatting engine"));

    // Upstream 500 error must surface as error (never silent rule-based fallback).
    let (base_err, _cap_err, h_err) = spawn_chat_mock(
        "500 Internal Server Error",
        r#"{"error":"upstream failed"}"#,
    );
    settings.set("llm_base_url", &base_err).unwrap();
    let err_500 = test_custom_mode_prompt_inner(&state, "Make bullets.", "hello world", "en")
        .await
        .unwrap_err();
    h_err.join().unwrap();
    assert_ne!(err_500.code, ErrorCode::InvalidInput);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dictation_history_persists_segments_without_prefixing_injected_text() {
    let segs = vec![TranscriptSegment {
        start_ms: 0,
        end_ms: 1500,
        text: "Hello team.".to_string(),
        raw_text: None,
        speaker: None,
    }];
    let outcome = BatchOutcome {
        transcription: TranscriptionResult {
            text: "hello team".to_string(),
            confidence: Some(0.95),
            language: "en".to_string(),
            duration_ms: 1500,
            segments: segs.clone(),
        },
        formatted_text: "Hello team.".to_string(),
        llm_engine: "openai_compat_cloud".to_string(),
        inject: InjectResult {
            success: true,
            strategy: InjectStrategy::Clipboard,
            chars_injected: 11,
            duration_ms: 4,
        },
        translation_fell_back: false,
    };

    let entry = build_dictation_history_entry(
        "d-1".to_string(),
        &outcome,
        "custom:mode-uuid".to_string(),
        "groq_whisper".to_string(),
        None,
        Some("code".to_string()),
    );
    assert_eq!(entry.mode, "custom:mode-uuid");
    assert_eq!(entry.text_formatted, "Hello team.");
    assert!(!entry.text_formatted.contains("[00:00]"));
    assert_eq!(entry.segments, Some(segs));
}

#[test]
fn file_transcription_request_and_rich_export_support_v010_fields() {
    let req: FileTranscriptionRequest = serde_json::from_str(
        r#"{"path":"a.wav","stt_engine":"groq","language":"en","llm_engine":null,"apply_dictionary":true}"#,
    )
    .unwrap();
    assert_eq!(req.mode, None);
    assert!(!req.include_timestamps);

    let (state, dir) = temp_state("export_wire");
    let export_dir = dir.join("out");
    std::fs::create_dir_all(&export_dir).unwrap();
    let canonical = export_dir.canonicalize().unwrap();
    remember_picker_paths(
        &state,
        PICKER_KIND_EXPORT_DIRECTORY,
        vec![canonical.clone()],
    );

    let item = TranscriptExport {
        source_path: r"C:\audio\demo.wav".to_string(),
        text: "Hello world.".to_string(),
        segments: Some(vec![TranscriptSegment {
            start_ms: 0,
            end_ms: 2100,
            text: "Hello world.".to_string(),
            raw_text: None,
            speaker: None,
        }]),
        duration_ms: Some(2100),
        language: Some("en".to_string()),
        include_timestamps: true,
    };

    let dir_str = canonical.to_string_lossy().into_owned();
    let srt_paths =
        export_transcripts_blocking(&state, &dir_str, ExportFormat::Srt, &[item]).unwrap();
    assert_eq!(srt_paths.len(), 1);
    let srt = std::fs::read_to_string(&srt_paths[0]).unwrap();
    assert!(srt.contains("00:00:00,000 --> 00:00:02,100"));

    let _ = std::fs::remove_dir_all(&dir);
}
