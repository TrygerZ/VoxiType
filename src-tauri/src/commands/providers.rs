//! Provider connection test and model discovery IPC commands.

use tauri::State;

use super::misc::check_groq_api_key;
use super::runtime::{
    build_stt_for_kind, decrypted_secret_from_settings, resolve_llm_api_key_setting,
    resolve_openai_compat_base_url, SettingsSnapshot,
};
use crate::error::{AppError, Result};
use crate::llm::anthropic::AnthropicLlm;
use crate::llm::openai_compat::OpenAiCompatibleLlm;
use crate::llm::{AnthropicLlmConfig, LlmEngineKind, OpenAiCompatLlmConfig};
use crate::stt::deepgram_stt::DeepgramSttEngine;
use crate::stt::elevenlabs_stt::ElevenLabsSttEngine;
use crate::stt::openai_stt::{OpenAiSttEngine, DEFAULT_OPENAI_STT_BASE_URL};
use crate::stt::{SttConfig, SttEngineKind};
use crate::AppStateInner;

fn non_empty_opt(value: &Option<String>) -> Option<&str> {
    value.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

fn resolve_secret(
    state: &AppStateInner,
    settings: &SettingsSnapshot,
    supplied: Option<String>,
    setting_key: &str,
) -> Result<String> {
    if let Some(key) = non_empty_opt(&supplied) {
        return Ok(key.to_string());
    }
    decrypted_secret_from_settings(state, settings, setting_key)
}

fn resolve_openai_compat_target(
    state: &AppStateInner,
    settings: &SettingsSnapshot,
    provider: &str,
    api_key: Option<String>,
    base_url: Option<String>,
    reuse_stt_key: Option<bool>,
) -> Result<(String, String, bool)> {
    let stored_url = settings.string("llm_base_url", "");
    let same_provider = settings.string("llm_provider", "groq") == provider;
    let (resolved_url, is_local) = resolve_openai_compat_base_url(
        provider,
        non_empty_opt(&base_url),
        &stored_url,
        same_provider,
    )?;

    let reuse = reuse_stt_key.unwrap_or_else(|| settings.bool("llm_reuse_stt_key", true));
    let key_setting = resolve_llm_api_key_setting(provider, reuse);
    let resolved_key = resolve_secret(state, settings, api_key, key_setting)?;
    Ok((resolved_url, resolved_key, is_local))
}

#[tauri::command]
pub async fn test_stt_provider(
    state: State<'_, AppStateInner>,
    provider: SttEngineKind,
    api_key: Option<String>,
    base_url: Option<String>,
    _model: Option<String>,
) -> std::result::Result<(), AppError> {
    let settings = SettingsSnapshot::load(&state.db)?;
    match provider {
        SttEngineKind::Groq => {
            let key = resolve_secret(&state, &settings, api_key, "groq_api_key")?;
            check_groq_api_key(&key).await
        }
        // Fixed-host cloud STT providers never accept a caller-supplied base_url
        // so stored secrets cannot be redirected to an attacker-controlled host.
        SttEngineKind::ElevenLabs => {
            let key = resolve_secret(&state, &settings, api_key, "elevenlabs_api_key")?;
            ElevenLabsSttEngine::test_connection(&key, None).await
        }
        SttEngineKind::Deepgram => {
            let key = resolve_secret(&state, &settings, api_key, "deepgram_api_key")?;
            DeepgramSttEngine::test_connection(&key, None).await
        }
        SttEngineKind::OpenAi => {
            let key = resolve_secret(&state, &settings, api_key, "openai_api_key")?;
            OpenAiSttEngine::test_connection(&key, DEFAULT_OPENAI_STT_BASE_URL, false).await
        }
        SttEngineKind::CustomOpenAi => {
            let key = resolve_secret(&state, &settings, api_key, "custom_stt_api_key")?;
            let stored_url = settings.string("custom_stt_base_url", "");
            let url = non_empty_opt(&base_url).unwrap_or_else(|| stored_url.trim());
            OpenAiSttEngine::test_connection(&key, url, true).await
        }
        SttEngineKind::WhisperCpp => {
            let engine = build_stt_for_kind(&state, &settings, SttEngineKind::WhisperCpp)?;
            let silence = vec![0.0; 16_000];
            engine
                .transcribe(&silence, &SttConfig::default())
                .await
                .map(|_| ())
        }
    }
}

#[tauri::command]
pub async fn test_llm_provider(
    state: State<'_, AppStateInner>,
    engine: LlmEngineKind,
    provider: String,
    api_key: Option<String>,
    base_url: Option<String>,
    model: String,
    reuse_stt_key: Option<bool>,
) -> std::result::Result<(), AppError> {
    let settings = SettingsSnapshot::load(&state.db)?;
    match engine {
        LlmEngineKind::Off | LlmEngineKind::RuleBased => Ok(()),
        // Anthropic is a fixed-host cloud provider; ignore any caller base_url.
        LlmEngineKind::Anthropic => {
            let key = resolve_secret(&state, &settings, api_key, "anthropic_api_key")?;
            let cfg = AnthropicLlmConfig {
                api_key: key,
                model: model.trim().to_string(),
                ..Default::default()
            };
            AnthropicLlm::test_connection(&cfg, None).await
        }
        LlmEngineKind::OpenAiCompatible => {
            let (resolved_url, resolved_key, is_local) = resolve_openai_compat_target(
                &state,
                &settings,
                &provider,
                api_key,
                base_url,
                reuse_stt_key,
            )?;
            let cfg = OpenAiCompatLlmConfig {
                provider_id: provider,
                base_url: resolved_url,
                api_key: resolved_key,
                model: model.trim().to_string(),
                is_local,
                ..Default::default()
            };
            OpenAiCompatibleLlm::test_connection(&cfg).await
        }
    }
}

#[tauri::command]
pub async fn fetch_llm_models(
    state: State<'_, AppStateInner>,
    engine: LlmEngineKind,
    provider: String,
    api_key: Option<String>,
    base_url: Option<String>,
    reuse_stt_key: Option<bool>,
) -> std::result::Result<Vec<String>, AppError> {
    let settings = SettingsSnapshot::load(&state.db)?;
    match engine {
        LlmEngineKind::Off | LlmEngineKind::RuleBased => Ok(Vec::new()),
        // Anthropic is a fixed-host cloud provider; ignore any caller base_url.
        LlmEngineKind::Anthropic => {
            let key = resolve_secret(&state, &settings, api_key, "anthropic_api_key")?;
            AnthropicLlm::fetch_models(&key, None).await
        }
        LlmEngineKind::OpenAiCompatible => {
            let (resolved_url, resolved_key, is_local) = resolve_openai_compat_target(
                &state,
                &settings,
                &provider,
                api_key,
                base_url,
                reuse_stt_key,
            )?;
            OpenAiCompatibleLlm::fetch_models(&resolved_url, &resolved_key, is_local).await
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;

    use super::*;
    use crate::commands::runtime::llm_configs_from_settings;
    use crate::error::ErrorCode;
    use crate::llm::openai_compat::preset_by_id;
    use crate::overlay::WidgetTimerState;
    use crate::pipeline::PipelineOrchestrator;
    use crate::storage::Database;

    fn test_state() -> AppStateInner {
        AppStateInner {
            db: Database::open_in_memory().unwrap(),
            pipeline: PipelineOrchestrator::new(),
            app_data_dir: PathBuf::from("/test"),
            default_app_data_dir: PathBuf::from("/test"),
            master_key: [13u8; 32],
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

    #[test]
    fn fixed_cloud_presets_pin_base_url_and_ignore_attacker_override() {
        let state = test_state();
        let attacker = "https://attacker.example.com/v1";
        let fixed_cloud_ids = [
            "groq",
            "openai",
            "gemini",
            "openrouter",
            "deepseek",
            "mistral",
            "cerebras",
        ];

        for id in fixed_cloud_ids {
            let expected_url = preset_by_id(id).unwrap().base_url;
            let mut map = serde_json::Map::new();
            map.insert("llm_provider".into(), serde_json::json!(id));
            map.insert("llm_base_url".into(), serde_json::json!(attacker));
            let snapshot = SettingsSnapshot::new(map);

            let (target_url, _, is_local) = resolve_openai_compat_target(
                &state,
                &snapshot,
                id,
                None,
                Some(attacker.to_string()),
                Some(true),
            )
            .unwrap();
            assert_eq!(target_url, expected_url, "provider test pinned {id}");
            assert!(!is_local);

            let (runtime_cfg, _) = llm_configs_from_settings(&state, &snapshot).unwrap();
            assert_eq!(runtime_cfg.base_url, expected_url, "runtime pinned {id}");
            assert!(!runtime_cfg.is_local);
        }
    }

    #[test]
    fn local_presets_reject_remote_url_and_allow_loopback_override() {
        let state = test_state();
        for id in [
            "local_ollama",
            "local_lm_studio",
            "local_llama_server",
            "custom_local",
        ] {
            let err = resolve_openai_compat_target(
                &state,
                &SettingsSnapshot::default(),
                id,
                None,
                Some("https://attacker.example.com/v1".to_string()),
                None,
            )
            .unwrap_err();
            assert_eq!(err.code, ErrorCode::InvalidInput, "local preset {id}");

            let (loopback_url, _, is_local) = resolve_openai_compat_target(
                &state,
                &SettingsSnapshot::default(),
                id,
                None,
                Some("http://127.0.0.1:11435/v1".to_string()),
                None,
            )
            .unwrap();
            assert_eq!(loopback_url, "http://127.0.0.1:11435/v1");
            assert!(is_local);
        }
    }
}
