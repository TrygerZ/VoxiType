//! Behavioral regression tests for settings validation, per-app mode rules,
//! language change events, and runtime config/history entry construction.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::commands::per_app::validate_per_app_mode;
use crate::commands::runtime::{
    active_mode_from_settings, build_dictation_history_entry, llm_configs_from_settings,
    stt_configs_from_settings, SettingsSnapshot,
};
use crate::commands::settings::validate_setting_value;
use crate::error::ErrorCode;
use crate::events::LanguageChanged;
use crate::injection::{InjectResult, InjectStrategy};
use crate::llm::LlmMode;
use crate::overlay::WidgetTimerState;
use crate::pipeline::batch::BatchOutcome;
use crate::pipeline::PipelineOrchestrator;
use crate::storage::{Database, PerAppMode, PerAppModeRepository};
use crate::stt::TranscriptionResult;
use crate::AppStateInner;

fn test_state() -> AppStateInner {
    AppStateInner {
        db: Database::open_in_memory().expect("in-memory db"),
        pipeline: PipelineOrchestrator::new(),
        app_data_dir: PathBuf::from("/test"),
        default_app_data_dir: PathBuf::from("/test"),
        master_key: [11u8; 32],
        _log_guard: None,
        stt_engine: std::sync::Mutex::new(None),
        last_picker_dirs: std::sync::Mutex::new(HashMap::new()),
        authorized_drop_paths: std::sync::Mutex::new(Vec::new()),
        widget_timer: WidgetTimerState::new(),
        mic_meter: crate::audio::MicMeterState::new(),
        whisper_server: std::sync::Arc::new(crate::stt::WhisperServerManager::new()),
        offline_downloads: crate::offline::OfflineDownloadState::new(),
    }
}

fn snapshot_with(pairs: &[(&str, serde_json::Value)]) -> SettingsSnapshot {
    let mut map = serde_json::Map::new();
    for (k, v) in pairs {
        map.insert((*k).to_string(), v.clone());
    }
    SettingsSnapshot::new(map)
}

#[test]
fn language_changed_payload_serializes_language_field() {
    let payload = serde_json::to_value(LanguageChanged {
        language: "id".to_string(),
    })
    .expect("serialize LanguageChanged");
    assert_eq!(payload, serde_json::json!({ "language": "id" }));
}

#[test]
fn active_mode_rejects_reserved_file_mode() {
    for reserved in ["file", "FILE", " file "] {
        let err = validate_setting_value("active_mode", &serde_json::json!(reserved))
            .expect_err("file mode must be rejected as active_mode");
        assert_eq!(err.code, ErrorCode::InvalidInput, "input {reserved:?}");
    }
    assert!(validate_setting_value("active_mode", &serde_json::json!("dictation")).is_ok());
    assert!(validate_setting_value("active_mode", &serde_json::json!("message")).is_ok());
    assert!(validate_setting_value("active_mode", &serde_json::json!("email")).is_ok());
}

#[test]
fn per_app_mode_validation_rejects_reserved_file_and_invalid_modes() {
    for bad_mode in ["file", "FILE", "", "   ", "bad\nmode"] {
        let mapping = PerAppMode {
            id: 0,
            app_process_name: "code.exe".to_string(),
            app_display_name: Some("VS Code".to_string()),
            mode_id: bad_mode.to_string(),
        };
        let err =
            validate_per_app_mode(&mapping).expect_err("invalid per-app mode_id must be rejected");
        assert_eq!(err.code, ErrorCode::InvalidInput, "mode_id {bad_mode:?}");
    }

    let valid = PerAppMode {
        id: 0,
        app_process_name: "code.exe".to_string(),
        app_display_name: Some("VS Code".to_string()),
        mode_id: "email".to_string(),
    };
    assert!(validate_per_app_mode(&valid).is_ok());
}

#[test]
fn legacy_file_active_and_per_app_modes_coerce_to_dictation() {
    let state = test_state();

    let active_file_snapshot = snapshot_with(&[("active_mode", serde_json::json!("file"))]);
    assert_eq!(
        active_mode_from_settings(&state.db, &active_file_snapshot, None),
        LlmMode::Dictation
    );

    PerAppModeRepository::new(&state.db)
        .upsert(&PerAppMode {
            id: 0,
            app_process_name: "notepad.exe".to_string(),
            app_display_name: None,
            mode_id: "file".to_string(),
        })
        .expect("insert legacy per-app row");
    let per_app_snapshot = snapshot_with(&[
        ("per_app_mode", serde_json::json!(true)),
        ("active_mode", serde_json::json!("email")),
    ]);
    assert_eq!(
        active_mode_from_settings(&state.db, &per_app_snapshot, Some("notepad.exe")),
        LlmMode::Dictation
    );
}

#[test]
fn llm_model_rejects_empty_and_whitespace() {
    for blank in ["", "   ", "\t\n"] {
        let err = validate_setting_value("llm_model", &serde_json::json!(blank))
            .expect_err("blank llm_model must be rejected");
        assert_eq!(err.code, ErrorCode::InvalidInput, "input {blank:?}");
    }
    assert!(
        validate_setting_value("llm_model", &serde_json::json!("llama-3.3-70b-versatile")).is_ok()
    );
}

#[test]
fn llm_configs_resolve_presets_models_and_reuse_stt_key() {
    let state = test_state();
    let enc = |plain: &str| crate::crypto::encrypt_api_key(plain, &state.master_key).unwrap();

    // Groq preset with llm_reuse_stt_key=true reads groq_api_key and custom model.
    let groq_reuse = snapshot_with(&[
        ("llm_provider", serde_json::json!("groq")),
        ("llm_model", serde_json::json!("llama-3.3-70b-versatile")),
        ("llm_reuse_stt_key", serde_json::json!(true)),
        ("groq_api_key", serde_json::json!(enc("stt-groq-key"))),
        ("groq_llm_api_key", serde_json::json!(enc("dedicated-groq"))),
    ]);
    let (openai, anthropic) = llm_configs_from_settings(&state, &groq_reuse).unwrap();
    assert_eq!(openai.base_url, "https://api.groq.com/openai/v1");
    assert_eq!(openai.model, "llama-3.3-70b-versatile");
    assert_eq!(openai.api_key, "stt-groq-key");
    assert!(!openai.is_local);
    // OpenAI-compatible model must not bleed into Anthropic override config.
    assert_eq!(anthropic.model, "claude-haiku-4-5");

    // Groq preset with llm_reuse_stt_key=false reads dedicated groq_llm_api_key.
    let groq_dedicated = snapshot_with(&[
        ("llm_provider", serde_json::json!("groq")),
        ("llm_model", serde_json::json!("   ")),
        ("llm_reuse_stt_key", serde_json::json!(false)),
        ("groq_api_key", serde_json::json!(enc("stt-groq-key"))),
        ("groq_llm_api_key", serde_json::json!(enc("dedicated-groq"))),
    ]);
    let (openai_ded, anthropic_blank) = llm_configs_from_settings(&state, &groq_dedicated).unwrap();
    assert_eq!(openai_ded.model, "llama-3.1-8b-instant");
    assert_eq!(openai_ded.api_key, "dedicated-groq");
    assert_eq!(anthropic_blank.model, "claude-haiku-4-5");

    // OpenAI preset toggles between openai_api_key and openai_llm_api_key.
    let openai_reuse = snapshot_with(&[
        ("llm_provider", serde_json::json!("openai")),
        ("llm_reuse_stt_key", serde_json::json!(true)),
        ("openai_api_key", serde_json::json!(enc("stt-openai-key"))),
        (
            "openai_llm_api_key",
            serde_json::json!(enc("dedicated-openai")),
        ),
    ]);
    let (oai_r, _) = llm_configs_from_settings(&state, &openai_reuse).unwrap();
    assert_eq!(oai_r.api_key, "stt-openai-key");
    assert_eq!(oai_r.base_url, "https://api.openai.com/v1");

    let openai_ded = snapshot_with(&[
        ("llm_provider", serde_json::json!("openai")),
        ("llm_reuse_stt_key", serde_json::json!(false)),
        ("openai_api_key", serde_json::json!(enc("stt-openai-key"))),
        (
            "openai_llm_api_key",
            serde_json::json!(enc("dedicated-openai")),
        ),
    ]);
    let (oai_d, _) = llm_configs_from_settings(&state, &openai_ded).unwrap();
    assert_eq!(oai_d.api_key, "dedicated-openai");

    // Local preset marks is_local=true and uses preset default URL.
    let local_snap = snapshot_with(&[
        ("llm_provider", serde_json::json!("local_ollama")),
        ("llm_model", serde_json::json!("")),
    ]);
    let (local_cfg, _) = llm_configs_from_settings(&state, &local_snap).unwrap();
    assert!(local_cfg.is_local);
    assert_eq!(local_cfg.base_url, "http://localhost:11434/v1");
    assert_eq!(local_cfg.model, "qwen2.5:3b");

    // Global Anthropic settings overridden to OpenAI-compatible must fall back to Groq preset,
    // not leave an empty base URL or forward a Claude model to OpenAI-compatible endpoints.
    let anthropic_global = snapshot_with(&[
        ("llm_engine", serde_json::json!("anthropic")),
        ("llm_provider", serde_json::json!("anthropic")),
        ("llm_base_url", serde_json::json!("")),
        ("llm_model", serde_json::json!("claude-sonnet-4-5")),
        ("llm_reuse_stt_key", serde_json::json!(true)),
        ("groq_api_key", serde_json::json!(enc("stt-groq-key"))),
        ("anthropic_api_key", serde_json::json!(enc("ant-key"))),
    ]);
    let (compat_override, ant_cfg) = llm_configs_from_settings(&state, &anthropic_global).unwrap();
    assert_eq!(compat_override.provider_id, "groq");
    assert_eq!(compat_override.base_url, "https://api.groq.com/openai/v1");
    assert_eq!(compat_override.model, "llama-3.1-8b-instant");
    assert_eq!(compat_override.api_key, "stt-groq-key");
    assert_eq!(ant_cfg.model, "claude-sonnet-4-5");
    assert_eq!(ant_cfg.api_key, "ant-key");
}

#[test]
fn stt_configs_fall_back_to_target_default_model_on_cross_provider_override() {
    use crate::stt::SttEngineKind;

    let state = test_state();
    let enc = |plain: &str| crate::crypto::encrypt_api_key(plain, &state.master_key).unwrap();

    // Global Groq settings with Whisper model overridden to Deepgram/ElevenLabs/OpenAI
    let groq_global = snapshot_with(&[
        ("stt_engine", serde_json::json!("groq")),
        ("stt_model", serde_json::json!("whisper-large-v3")),
        ("groq_api_key", serde_json::json!(enc("gsk-1"))),
        ("deepgram_api_key", serde_json::json!(enc("dg-1"))),
        ("elevenlabs_api_key", serde_json::json!(enc("xi-1"))),
        ("openai_api_key", serde_json::json!(enc("sk-1"))),
    ]);
    let groq_cfg = stt_configs_from_settings(&state, &groq_global, SttEngineKind::Groq).unwrap();
    assert_eq!(groq_cfg.groq.model, "whisper-large-v3");

    let dg_cfg = stt_configs_from_settings(&state, &groq_global, SttEngineKind::Deepgram).unwrap();
    assert_eq!(dg_cfg.deepgram.model, "nova-3");
    assert_eq!(dg_cfg.deepgram.api_key, "dg-1");

    let el_cfg =
        stt_configs_from_settings(&state, &groq_global, SttEngineKind::ElevenLabs).unwrap();
    assert_eq!(el_cfg.elevenlabs.model, "scribe_v2");

    let oai_cfg = stt_configs_from_settings(&state, &groq_global, SttEngineKind::OpenAi).unwrap();
    assert_eq!(oai_cfg.openai.model, "gpt-4o-mini-transcribe");

    // Reverse: global Deepgram settings overridden to Groq falls back to Groq default model.
    let dg_global = snapshot_with(&[
        ("stt_engine", serde_json::json!("deepgram")),
        ("stt_model", serde_json::json!("nova-2")),
        ("groq_api_key", serde_json::json!(enc("gsk-1"))),
        ("deepgram_api_key", serde_json::json!(enc("dg-1"))),
    ]);
    let groq_override = stt_configs_from_settings(&state, &dg_global, SttEngineKind::Groq).unwrap();
    assert_eq!(groq_override.groq.model, "whisper-large-v3-turbo");
    let dg_same = stt_configs_from_settings(&state, &dg_global, SttEngineKind::Deepgram).unwrap();
    assert_eq!(dg_same.deepgram.model, "nova-2");
}

#[test]
fn build_dictation_history_entry_preserves_app_context() {
    let outcome = BatchOutcome {
        transcription: TranscriptionResult {
            text: "hello world".to_string(),
            confidence: Some(0.95),
            language: "en".to_string(),
            duration_ms: 1200,
            segments: Vec::new(),
        },
        formatted_text: "Hello, world.".to_string(),
        llm_engine: "groq_llm".to_string(),
        inject: InjectResult {
            success: true,
            strategy: InjectStrategy::Clipboard,
            chars_injected: 13,
            duration_ms: 5,
        },
        translation_fell_back: false,
    };

    let entry = build_dictation_history_entry(
        "entry-1".to_string(),
        &outcome,
        "dictation".to_string(),
        "groq_whisper".to_string(),
        Some("id".to_string()),
        Some("code.exe".to_string()),
    );

    assert_eq!(entry.id, "entry-1");
    assert_eq!(entry.app_context.as_deref(), Some("code.exe"));
    assert_eq!(entry.target_lang.as_deref(), Some("id"));
    assert_eq!(entry.word_count, 2);
    assert_eq!(entry.character_count, 13);
    assert_eq!(entry.mode, "dictation");

    let entry_no_app = build_dictation_history_entry(
        "entry-2".to_string(),
        &outcome,
        "dictation".to_string(),
        "groq_whisper".to_string(),
        None,
        None,
    );
    assert_eq!(entry_no_app.app_context, None);
    assert_eq!(entry_no_app.target_lang, None);
}

#[test]
fn all_boolean_setting_keys_reject_non_booleans() {
    let bool_keys = [
        "onboarding_completed",
        "sound_cues",
        "command_mode",
        "telemetry",
        "per_app_mode",
        "translation_enabled",
        "auto_start",
        "auto_update",
    ];

    for key in bool_keys {
        assert!(
            validate_setting_value(key, &serde_json::json!(true)).is_ok(),
            "{key} must accept true"
        );
        assert!(
            validate_setting_value(key, &serde_json::json!(false)).is_ok(),
            "{key} must accept false"
        );
        for bad in [
            serde_json::json!("true"),
            serde_json::json!(1),
            serde_json::json!(null),
            serde_json::json!({}),
        ] {
            let err =
                validate_setting_value(key, &bad).expect_err("non-boolean value must be rejected");
            assert_eq!(err.code, ErrorCode::InvalidInput, "key {key}, bad {bad}");
        }
    }
}
