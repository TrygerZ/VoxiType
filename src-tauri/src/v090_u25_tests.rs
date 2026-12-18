//! Mandor-owned contract tests for v0.9.0 U2.5:
//! - Fresh-install LLM default ("off") and idempotent startup migration for legacy ollama/groq
//! - All 14 encrypted setting keys masked in sanitize_settings_for_frontend
//! - Validation of 6 STT engines, 4 LLM engines, 13 LLM providers, SSRF base URLs, and new booleans
//! - Runtime hotword-on-auto propagation into SttConfig (both hotwords and initial_prompt)
//! - open_url allowlist covering all supported cloud STT and LLM provider consoles

use serde_json::json;

use crate::commands::misc::validate_open_url;
use crate::commands::runtime::{build_stt_config_from_settings, SettingsSnapshot};
use crate::commands::settings::{
    sanitize_settings_for_frontend, validate_setting_value, ENCRYPTED_SETTING_KEYS,
};
use crate::error::ErrorCode;
use crate::migrate_legacy_llm_settings;
use crate::storage::dictionary::UNIVERSAL_LANGUAGE;
use crate::storage::{Database, DictionaryEntry, DictionaryRepository, SettingsManager};

#[test]
fn fresh_db_seeds_llm_engine_off_and_new_v090_defaults() {
    let db = Database::open_in_memory().unwrap();
    let mgr = SettingsManager::new(&db);

    assert_eq!(
        mgr.get::<String>("llm_engine").unwrap().as_deref(),
        Some("off")
    );
    assert_eq!(mgr.get::<String>("llm_model").unwrap().as_deref(), Some(""));
    assert_eq!(
        mgr.get::<bool>("hotwords_on_auto_all").unwrap(),
        Some(false)
    );
    assert_eq!(mgr.get::<bool>("llm_reuse_stt_key").unwrap(), Some(true));
}

#[test]
fn startup_migration_converts_legacy_ollama_and_groq_idempotently() {
    // Case 1: Legacy Ollama user with qwen2.5:3b
    let db1 = Database::open_in_memory().unwrap();
    let mgr1 = SettingsManager::new(&db1);
    mgr1.set("llm_engine", &"ollama").unwrap();
    mgr1.set("llm_model", &"qwen2.5:3b").unwrap();

    migrate_legacy_llm_settings(&db1).unwrap();
    assert_eq!(
        mgr1.get::<String>("llm_engine").unwrap().as_deref(),
        Some("openai_compatible")
    );
    assert_eq!(
        mgr1.get::<String>("llm_provider").unwrap().as_deref(),
        Some("local_ollama")
    );
    assert_eq!(
        mgr1.get::<String>("llm_base_url").unwrap().as_deref(),
        Some("http://localhost:11434/v1")
    );
    assert_eq!(
        mgr1.get::<String>("llm_model").unwrap().as_deref(),
        Some("qwen2.5:3b")
    );
    // Idempotent second pass
    migrate_legacy_llm_settings(&db1).unwrap();
    assert_eq!(
        mgr1.get::<String>("llm_provider").unwrap().as_deref(),
        Some("local_ollama")
    );

    // Case 2: Legacy Groq user who still had the seeded qwen2.5:3b model
    let db2 = Database::open_in_memory().unwrap();
    let mgr2 = SettingsManager::new(&db2);
    mgr2.set("llm_engine", &"groq").unwrap();
    mgr2.set("llm_model", &"qwen2.5:3b").unwrap();

    migrate_legacy_llm_settings(&db2).unwrap();
    assert_eq!(
        mgr2.get::<String>("llm_engine").unwrap().as_deref(),
        Some("openai_compatible")
    );
    assert_eq!(
        mgr2.get::<String>("llm_provider").unwrap().as_deref(),
        Some("groq")
    );
    assert_eq!(
        mgr2.get::<String>("llm_base_url").unwrap().as_deref(),
        Some("https://api.groq.com/openai/v1")
    );
    assert_eq!(mgr2.get::<bool>("llm_reuse_stt_key").unwrap(), Some(true));
    assert_eq!(
        mgr2.get::<String>("llm_model").unwrap().as_deref(),
        Some("llama-3.1-8b-instant")
    );

    // Case 3: Legacy Groq user with a custom model preserves that model
    let db3 = Database::open_in_memory().unwrap();
    let mgr3 = SettingsManager::new(&db3);
    mgr3.set("llm_engine", &"groq").unwrap();
    mgr3.set("llm_model", &"llama-3.3-70b-versatile").unwrap();

    migrate_legacy_llm_settings(&db3).unwrap();
    assert_eq!(
        mgr3.get::<String>("llm_model").unwrap().as_deref(),
        Some("llama-3.3-70b-versatile")
    );
}

#[test]
fn sanitize_settings_masks_all_14_encrypted_api_keys() {
    let expected_keys = [
        "groq_api_key",
        "elevenlabs_api_key",
        "deepgram_api_key",
        "openai_api_key",
        "custom_stt_api_key",
        "anthropic_api_key",
        "gemini_api_key",
        "openrouter_api_key",
        "deepseek_api_key",
        "mistral_api_key",
        "cerebras_api_key",
        "custom_llm_api_key",
        "groq_llm_api_key",
        "openai_llm_api_key",
    ];
    assert_eq!(ENCRYPTED_SETTING_KEYS.len(), 14);
    for key in expected_keys {
        assert!(
            ENCRYPTED_SETTING_KEYS.contains(&key),
            "missing encrypted key '{key}'"
        );
    }

    let mut payload = json!({
        "groq_api_key": "enc:v1:abc",
        "anthropic_api_key": "enc:v1:xyz",
        "openai_api_key": ""
    });
    sanitize_settings_for_frontend(&mut payload);

    let obj = payload.as_object().unwrap();
    for key in expected_keys {
        assert_eq!(obj.get(key).and_then(|v| v.as_str()), Some(""));
        let expected_set = key == "groq_api_key" || key == "anthropic_api_key";
        assert_eq!(
            obj.get(&format!("{key}_set")).and_then(|v| v.as_bool()),
            Some(expected_set),
            "unexpected _set flag for '{key}'"
        );
    }
}

#[test]
fn settings_validation_enforces_v090_engines_providers_urls_and_booleans() {
    for stt in [
        "groq",
        "elevenlabs",
        "deepgram",
        "openai",
        "custom_openai",
        "whisper_cpp",
    ] {
        assert!(validate_setting_value("stt_engine", &json!(stt)).is_ok());
    }

    for llm in ["off", "rule_based", "openai_compatible", "anthropic"] {
        assert!(validate_setting_value("llm_engine", &json!(llm)).is_ok());
    }
    for removed in ["ollama", "groq"] {
        let err = validate_setting_value("llm_engine", &json!(removed)).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidInput);
    }

    for provider in [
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
        "anthropic",
    ] {
        assert!(validate_setting_value("llm_provider", &json!(provider)).is_ok());
    }

    // URL SSRF checks on custom_stt_base_url and llm_base_url
    for key in ["custom_stt_base_url", "llm_base_url"] {
        assert!(validate_setting_value(key, &json!("")).is_ok());
        assert!(validate_setting_value(key, &json!("https://api.openai.com/v1")).is_ok());
        assert!(validate_setting_value(key, &json!("http://localhost:11434/v1")).is_ok());
        let err = validate_setting_value(key, &json!("http://evil.com/v1")).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidInput);
    }

    for bool_key in ["llm_reuse_stt_key", "hotwords_on_auto_all"] {
        assert!(validate_setting_value(bool_key, &json!(true)).is_ok());
        assert!(validate_setting_value(bool_key, &json!(false)).is_ok());
        let err = validate_setting_value(bool_key, &json!("true")).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidInput);
    }
}

#[test]
fn runtime_stt_config_populates_universal_and_opt_in_auto_hotwords() {
    let db = Database::open_in_memory().unwrap();
    let repo = DictionaryRepository::new(&db);
    repo.upsert(&DictionaryEntry {
        id: "1".into(),
        word: "VoxiType".into(),
        pronunciation: None,
        category: "custom".into(),
        replacement: None,
        language: UNIVERSAL_LANGUAGE.into(),
        usage_count: 0,
        is_active: true,
    })
    .unwrap();
    repo.upsert(&DictionaryEntry {
        id: "2".into(),
        word: "Kubernetes".into(),
        pronunciation: None,
        category: "custom".into(),
        replacement: None,
        language: "en".into(),
        usage_count: 0,
        is_active: true,
    })
    .unwrap();

    // Auto with hotwords_on_auto_all = false -> only Universal word
    let mut map_default = serde_json::Map::new();
    map_default.insert("stt_language".into(), json!("auto"));
    map_default.insert("hotwords_on_auto_all".into(), json!(false));
    let cfg_default = build_stt_config_from_settings(&db, &SettingsSnapshot::new(map_default));
    assert_eq!(cfg_default.hotwords, vec!["VoxiType".to_string()]);
    assert!(cfg_default
        .initial_prompt
        .as_deref()
        .is_some_and(|p| p.contains("VoxiType") && !p.contains("Kubernetes")));

    // Auto with hotwords_on_auto_all = true -> all active words
    let mut map_all = serde_json::Map::new();
    map_all.insert("stt_language".into(), json!("auto"));
    map_all.insert("hotwords_on_auto_all".into(), json!(true));
    let cfg_all = build_stt_config_from_settings(&db, &SettingsSnapshot::new(map_all));
    assert_eq!(cfg_all.hotwords.len(), 2);
    assert!(cfg_all.hotwords.contains(&"VoxiType".to_string()));
    assert!(cfg_all.hotwords.contains(&"Kubernetes".to_string()));
}

#[test]
fn open_url_allowlist_covers_all_supported_provider_consoles() {
    let allowed = [
        "https://console.groq.com/keys",
        "https://elevenlabs.io/app/settings/api-keys",
        "https://console.deepgram.com/",
        "https://platform.openai.com/api-keys",
        "https://console.anthropic.com/settings/keys",
        "https://aistudio.google.com/apikey",
        "https://openrouter.ai/keys",
        "https://platform.deepseek.com/api_keys",
        "https://console.mistral.ai/api-keys",
        "https://cloud.cerebras.ai/",
        "https://github.com/TrygerZ/VoxiType",
        "https://huggingface.co/ggerganov/whisper.cpp",
    ];
    for url in allowed {
        assert!(
            validate_open_url(url).is_ok(),
            "expected '{url}' to be allowed by open_url"
        );
    }
    assert!(validate_open_url("https://evil.example.com/keys").is_err());
}
