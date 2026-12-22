//! Settings commands.

use serde_json::Value;
use tauri::{AppHandle, Manager, Runtime, State};
use tauri_plugin_autostart::ManagerExt;

use crate::commands::runtime::{MAX_WHISPER_THREADS, MIN_WHISPER_THREADS};
use crate::error::AppError;
use crate::storage::SettingsManager;
use crate::AppStateInner;

pub const ENCRYPTED_SETTING_KEYS: &[&str] = &[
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

#[tauri::command]
pub fn get_settings(state: State<'_, AppStateInner>) -> std::result::Result<Value, AppError> {
    let mut all = SettingsManager::new(&state.db).all()?;
    sanitize_settings_for_frontend(&mut all);
    Ok(all)
}

pub(crate) fn sanitize_settings_for_frontend(all: &mut Value) {
    // Never leak secrets or sealed binary tokens to the frontend.
    if let Value::Object(map) = all {
        for &key in ENCRYPTED_SETTING_KEYS {
            let has_key = map
                .get(key)
                .and_then(|v| v.as_str())
                .is_some_and(|s| !s.is_empty());
            map.insert(key.to_string(), Value::String(String::new()));
            map.insert(format!("{key}_set"), Value::Bool(has_key));
        }
        for &token_key in &["whisper_cpp_binary_token", "whisper_server_binary_token"] {
            if map.contains_key(token_key) {
                map.insert(token_key.to_string(), Value::String(String::new()));
            }
        }
    }
}

/// Keys the frontend may write via `update_setting`. Anything else is rejected
/// at the IPC boundary so a compromised page can't pollute config.
/// `whisper_cpp_binary_path`, `whisper_cpp_model_path`, and
/// `whisper_cpp_binary_token` are intentionally absent: writing them requires
/// `set_whisper_cpp_paths`, which only accepts paths previously returned by the
/// native file picker and seals the matching token (see commands::misc).
/// `hotkey` and `floating_widget` have their own commands; `floating_widget_pos`
/// is written backend-side only.
const SETTABLE_KEYS: &[&str] = &[
    "onboarding_completed",
    "onboarding_resume_step",
    "language",
    "theme",
    "history_retention_days",
    "sound_cues",
    "stt_engine",
    "stt_language",
    "stt_model",
    "custom_stt_base_url",
    "hotwords_on_auto_all",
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
    "whisper_cpp_threads",
    "whisper_cpp_mode",
    "whisper_server_idle_unload_minutes",
    "auto_start",
    "auto_update",
    "command_mode",
    "telemetry",
    "mic_device",
    "llm_engine",
    "llm_provider",
    "llm_base_url",
    "llm_reuse_stt_key",
    "llm_model",
    "per_app_mode",
    "active_mode",
    "translation_enabled",
    "translation_target",
    "floating_widget_auto_hide_seconds",
];

pub(crate) fn is_settable_key(key: &str) -> bool {
    SETTABLE_KEYS.contains(&key)
}

#[tauri::command]
pub fn update_setting<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppStateInner>,
    key: String,
    value: Value,
) -> std::result::Result<(), AppError> {
    if !is_settable_key(&key) {
        return Err(AppError::internal(format!("Unknown setting key '{key}'")));
    }
    validate_setting_value(&key, &value)?;
    if key == "active_mode" {
        if let Some(mode_id) = value.as_str() {
            validate_custom_mode_ref(&state.db, "Setting 'active_mode'", mode_id)?;
        }
    }
    let encoded = encode_setting_value(&key, &value, &state.master_key)?;
    SettingsManager::new(&state.db).set_raw(&key, &encoded)?;
    if key == "theme" {
        if let Some(theme_str) = value.as_str() {
            crate::events::emit_theme_changed(&app, theme_str);
        }
    }
    if key == "language" {
        if let Some(lang_str) = value.as_str() {
            crate::events::emit_language_changed(&app, lang_str);
        }
    }
    if key == "floating_widget_auto_hide_seconds" {
        crate::overlay::reset_idle_timer_and_reconcile(&app);
    }
    if key == "whisper_server_idle_unload_minutes" {
        if let Some(mins) = value.as_u64().and_then(|v| u32::try_from(v).ok()) {
            state.whisper_server.set_idle_unload_minutes(mins);
        }
    }
    if key == "whisper_cpp_mode" && value.as_str() == Some("byo_cli") {
        state.whisper_server.stop();
    }
    if key == "auto_start" {
        // The setting is persisted first; startup reconciliation retries the
        // apply, so a failure here self-heals on the next launch. Validation
        // above already rejects non-bools; this guard is defense in depth.
        let enabled = value
            .as_bool()
            .ok_or_else(|| AppError::invalid_input("Setting 'auto_start' must be a boolean"))?;
        apply_autostart(&app, enabled)?;
    }
    Ok(())
}

/// Apply the desired startup registration (Windows Run key, macOS LaunchAgent,
/// or Linux XDG autostart via the plugin). No-ops in debug builds so
/// `tauri dev` binaries never pollute the user's startup entries.
pub(crate) fn apply_autostart<R: Runtime>(
    app: &AppHandle<R>,
    enabled: bool,
) -> std::result::Result<(), AppError> {
    if cfg!(debug_assertions) {
        tracing::debug!("Skipping autostart change in debug build (enabled={enabled})");
        return Ok(());
    }
    let manager = app.autolaunch();
    let result = if enabled {
        manager.enable()
    } else {
        manager.disable()
    };
    result.map_err(|e| AppError::internal(format!("Failed to update autostart: {e}")))
}

pub(crate) fn validate_auto_hide_seconds(value: &Value) -> std::result::Result<u64, AppError> {
    let secs = value
        .as_i64()
        .filter(|&v| v >= 0)
        .map(|v| v as u64)
        .ok_or_else(|| {
            AppError::invalid_input(
                "Setting 'floating_widget_auto_hide_seconds' must be an integer",
            )
        })?;
    if secs != 0 && !(3..=60).contains(&secs) {
        return Err(AppError::invalid_input(
            "Setting 'floating_widget_auto_hide_seconds' must be 0 or between 3 and 60",
        ));
    }
    Ok(secs)
}

const WHISPER_CPP_MODES: &[&str] = &["managed_server", "byo_cli"];
const MAX_IDLE_UNLOAD_MINUTES: u64 = 120;

fn validate_idle_unload_minutes(value: &Value) -> std::result::Result<(), AppError> {
    let valid = value
        .as_u64()
        .is_some_and(|mins| mins == 0 || (1..=MAX_IDLE_UNLOAD_MINUTES).contains(&mins));
    if !valid {
        return Err(AppError::invalid_input(format!(
            "Setting 'whisper_server_idle_unload_minutes' must be 0 or an integer between 1 and {MAX_IDLE_UNLOAD_MINUTES}"
        )));
    }
    Ok(())
}

/// Reject a whisper.cpp thread count outside the range the engine honors.
/// Read-side clamping (see `runtime::whisper_cpp_config_from_settings`) stays
/// for legacy rows; this stops a compromised webview from persisting one.
fn validate_whisper_threads(value: &Value) -> std::result::Result<(), AppError> {
    let in_range = value.as_u64().is_some_and(|v| {
        (u64::from(MIN_WHISPER_THREADS)..=u64::from(MAX_WHISPER_THREADS)).contains(&v)
    });
    if !in_range {
        return Err(AppError::invalid_input(format!(
            "Setting 'whisper_cpp_threads' must be an integer between {MIN_WHISPER_THREADS} and {MAX_WHISPER_THREADS}"
        )));
    }
    Ok(())
}

/// Upper bound for the serialized JSON of any single setting value. Bounds
/// what a compromised webview can persist into the settings table.
const MAX_SETTING_JSON_BYTES: usize = 64 * 1024;
/// Longest accepted identifier-like string setting (mic device id, model name).
const MAX_SETTING_STRING_LEN: usize = 4 * 1024;
/// Longest accepted custom mode id (built-ins are shorter; custom ids exist).
const MAX_ACTIVE_MODE_LEN: usize = 64;

const STT_ENGINES: &[&str] = &[
    "groq",
    "elevenlabs",
    "deepgram",
    "openai",
    "custom_openai",
    "whisper_cpp",
];
const LLM_ENGINES: &[&str] = &["off", "rule_based", "openai_compatible", "anthropic"];
const LLM_PROVIDERS: &[&str] = &[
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
];
const UI_LANGUAGES: &[&str] = &["en", "id"];
const THEMES: &[&str] = &["dark", "light", "system"];
const MIN_RETENTION_DAYS: i64 = 7;
const MAX_RETENTION_DAYS: i64 = 3650;
const ONBOARDING_RESUME_STEPS: &[&str] = &[
    "welcome",
    "quick_settings",
    "microphone",
    "stt_setup",
    "data_directory",
    "hotkey",
    "smoke_test",
    "complete",
];

/// Validate a setting value at the write boundary. Enum-valued keys are
/// checked against their known sets so garbage can never persist and degrade
/// silently at read time (M-6); every value is length-capped (M-13).
pub(crate) fn validate_setting_value(
    key: &str,
    value: &Value,
) -> std::result::Result<(), AppError> {
    let serialized = serde_json::to_string(value)?;
    if serialized.len() > MAX_SETTING_JSON_BYTES {
        return Err(AppError::invalid_input(format!(
            "Setting '{key}' exceeds {MAX_SETTING_JSON_BYTES} bytes"
        )));
    }
    match key {
        "stt_engine" => validate_enum(key, value, STT_ENGINES),
        "llm_engine" => validate_enum(key, value, LLM_ENGINES),
        "llm_provider" => validate_enum(key, value, LLM_PROVIDERS),
        "custom_stt_base_url" | "llm_base_url" => validate_optional_base_url(key, value),
        "language" => validate_enum(key, value, UI_LANGUAGES),
        "theme" => validate_enum(key, value, THEMES),
        "history_retention_days" => validate_history_retention_days(value),
        "onboarding_resume_step" => validate_onboarding_resume_step(value),
        // stt_language accepts the "auto" sentinel in addition to a language code.
        "stt_language" => validate_language_or_auto(key, value),
        "translation_target" => validate_language_code(key, value),
        "active_mode" => validate_active_mode(value),
        "mic_device" | "stt_model" => {
            validate_string_len(key, value, MAX_SETTING_STRING_LEN)?;
            Ok(())
        }
        "llm_model" => validate_non_empty_string_len(key, value, MAX_SETTING_STRING_LEN),
        "floating_widget_auto_hide_seconds" => validate_auto_hide_seconds(value).map(|_| ()),
        "whisper_cpp_threads" => validate_whisper_threads(value),
        "whisper_cpp_mode" => validate_enum(key, value, WHISPER_CPP_MODES),
        "whisper_server_idle_unload_minutes" => validate_idle_unload_minutes(value),
        "onboarding_completed"
        | "sound_cues"
        | "command_mode"
        | "telemetry"
        | "per_app_mode"
        | "translation_enabled"
        | "auto_start"
        | "auto_update"
        | "llm_reuse_stt_key"
        | "hotwords_on_auto_all" => validate_bool(key, value),
        k if ENCRYPTED_SETTING_KEYS.contains(&k) => {
            validate_string_len(key, value, MAX_SETTING_STRING_LEN)?;
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Accept empty string (use provider default) or a validated API base URL.
fn validate_optional_base_url(key: &str, value: &Value) -> std::result::Result<(), AppError> {
    let raw = validate_string_len(key, value, MAX_SETTING_STRING_LEN)?;
    if raw.trim().is_empty() {
        return Ok(());
    }
    crate::util::validate_api_base_url(raw)?;
    Ok(())
}

/// Accept 0 (never prune) or a retention window from 7 to 3650 days.
fn validate_history_retention_days(value: &Value) -> std::result::Result<(), AppError> {
    let days = value.as_i64().ok_or_else(|| {
        AppError::invalid_input("Setting 'history_retention_days' must be an integer")
    })?;
    if days != 0 && !(MIN_RETENTION_DAYS..=MAX_RETENTION_DAYS).contains(&days) {
        return Err(AppError::invalid_input(format!(
            "Setting 'history_retention_days' must be 0 or between {MIN_RETENTION_DAYS} and {MAX_RETENTION_DAYS}"
        )));
    }
    Ok(())
}

/// Accept null, empty string (cleared), or a known onboarding step id.
fn validate_onboarding_resume_step(value: &Value) -> std::result::Result<(), AppError> {
    if value.is_null() {
        return Ok(());
    }
    let step = value.as_str().ok_or_else(|| {
        AppError::invalid_input("Setting 'onboarding_resume_step' must be a string or null")
    })?;
    if !step.is_empty() && !ONBOARDING_RESUME_STEPS.contains(&step) {
        return Err(AppError::invalid_input(format!(
            "Setting 'onboarding_resume_step' has unknown step '{step}'"
        )));
    }
    Ok(())
}

/// Reject a value that is not a JSON boolean for `key`. This runs before the
/// value is encoded and persisted, so a non-bool can never reach the store.
fn validate_bool(key: &str, value: &Value) -> std::result::Result<(), AppError> {
    if value.is_boolean() {
        return Ok(());
    }
    Err(AppError::invalid_input(format!(
        "Setting '{key}' must be a boolean"
    )))
}

/// Reject a value that is not one of the known strings for `key`.
fn validate_enum(key: &str, value: &Value, allowed: &[&str]) -> std::result::Result<(), AppError> {
    let s = value
        .as_str()
        .ok_or_else(|| AppError::invalid_input(format!("Setting '{key}' must be a string")))?;
    if !allowed.contains(&s) {
        return Err(AppError::invalid_input(format!(
            "Setting '{key}' has unknown value '{s}'"
        )));
    }
    Ok(())
}

/// Accept "auto" or a language code for `stt_language`.
pub(crate) fn validate_language_or_auto(
    key: &str,
    value: &Value,
) -> std::result::Result<(), AppError> {
    if value.as_str() == Some("auto") {
        return Ok(());
    }
    validate_language_code(key, value)
}

/// Accept a language code: two or three lowercase letters, optional
/// `-`/`_` region suffix of two letters (e.g. "en", "id", "pt-BR"). The
/// region is case-insensitive to accept the ISO 3166 uppercase convention.
fn validate_language_code(key: &str, value: &Value) -> std::result::Result<(), AppError> {
    let s = value
        .as_str()
        .ok_or_else(|| AppError::invalid_input(format!("Setting '{key}' must be a string")))?;
    let mut parts = s.split(['-', '_']);
    let base = parts.next().unwrap_or("");
    let region = parts.next();
    let valid_base = (2..=3).contains(&base.len()) && base.chars().all(|c| c.is_ascii_lowercase());
    let valid_region = match region {
        None => true,
        Some(r) => r.len() == 2 && r.chars().all(|c| c.is_ascii_alphabetic()),
    };
    if !valid_base || !valid_region || parts.next().is_some() {
        return Err(AppError::invalid_input(format!(
            "Setting '{key}' has invalid language code '{s}'"
        )));
    }
    Ok(())
}

/// Validate a mode id for `active_mode` or `per_app_modes`.
/// Custom mode ids are allowed, but bounded, non-empty, free of control
/// characters, and must not collide with the reserved `"file"` history mode.
pub(crate) fn validate_mode_id(field: &str, mode_id: &str) -> std::result::Result<(), AppError> {
    let trimmed = mode_id.trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid_input(format!(
            "{field} must not be empty"
        )));
    }
    if trimmed != mode_id {
        return Err(AppError::invalid_input(format!(
            "{field} must not have leading or trailing whitespace"
        )));
    }
    if trimmed.eq_ignore_ascii_case("file") {
        return Err(AppError::invalid_input(format!(
            "{field} cannot use reserved mode 'file'"
        )));
    }
    if mode_id.chars().count() > MAX_ACTIVE_MODE_LEN {
        return Err(AppError::invalid_input(format!(
            "{field} exceeds {MAX_ACTIVE_MODE_LEN} characters"
        )));
    }
    if mode_id.chars().any(char::is_control) {
        return Err(AppError::invalid_input(format!(
            "{field} must not contain control characters"
        )));
    }
    Ok(())
}

/// Validate a mode id against syntax rules and verify that `custom:<id>`
/// references an existing row in `custom_modes`.
pub(crate) fn validate_custom_mode_ref(
    db: &crate::storage::Database,
    field: &str,
    mode_id: &str,
) -> std::result::Result<(), AppError> {
    validate_mode_id(field, mode_id)?;
    if let Some(custom_id) = crate::storage::parse_custom_mode_id(mode_id.trim()) {
        let exists = crate::storage::CustomModeRepository::new(db)
            .get(custom_id)?
            .is_some();
        if !exists {
            return Err(AppError::invalid_input(format!(
                "Custom mode not found: {custom_id}"
            )));
        }
    }
    Ok(())
}

/// Custom mode ids are allowed, but bounded and free of control characters.
fn validate_active_mode(value: &Value) -> std::result::Result<(), AppError> {
    let s = value
        .as_str()
        .ok_or_else(|| AppError::invalid_input("Setting 'active_mode' must be a string"))?;
    validate_mode_id("Setting 'active_mode'", s)
}

fn validate_string_len<'a>(
    key: &str,
    value: &'a Value,
    max: usize,
) -> std::result::Result<&'a str, AppError> {
    let s = value
        .as_str()
        .ok_or_else(|| AppError::invalid_input(format!("Setting '{key}' must be a string")))?;
    if s.chars().count() > max {
        return Err(AppError::invalid_input(format!(
            "Setting '{key}' exceeds {max} characters"
        )));
    }
    Ok(s)
}

fn validate_non_empty_string_len(
    key: &str,
    value: &Value,
    max: usize,
) -> std::result::Result<(), AppError> {
    let s = validate_string_len(key, value, max)?;
    if s.trim().is_empty() {
        return Err(AppError::invalid_input(format!(
            "Setting '{key}' must not be empty"
        )));
    }
    Ok(())
}

fn encode_setting_value(
    key: &str,
    value: &Value,
    master_key: &[u8; 32],
) -> std::result::Result<String, AppError> {
    if ENCRYPTED_SETTING_KEYS.contains(&key) {
        // Prevent accidental type coercion from clearing the stored secret.
        let plain = value
            .as_str()
            .ok_or_else(|| AppError::invalid_input(format!("Setting '{key}' must be a string")))?;
        // Trim before encrypting: a pasted trailing space passes Test (which
        // trims) but breaks dictation auth. Empty stays empty.
        let enc = crate::crypto::encrypt_api_key(plain.trim(), master_key)?;
        Ok(serde_json::to_string(&enc)?)
    } else {
        Ok(serde_json::to_string(value)?)
    }
}

#[tauri::command]
pub fn set_floating_widget_enabled<R: Runtime>(
    app: AppHandle<R>,
    enabled: bool,
) -> std::result::Result<(), AppError> {
    let state = app.state::<AppStateInner>();
    SettingsManager::new(&state.db).set("floating_widget", &enabled)?;
    crate::overlay::apply_enabled(&app, enabled);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_covers_known_keys() {
        for known in [
            "onboarding_completed",
            "language",
            "groq_api_key",
            "whisper_cpp_threads",
            "llm_engine",
            "active_mode",
            "floating_widget_auto_hide_seconds",
            "theme",
            "history_retention_days",
            "onboarding_resume_step",
        ] {
            assert!(
                SETTABLE_KEYS.contains(&known),
                "expected '{known}' in SETTABLE_KEYS"
            );
        }
    }

    #[test]
    fn validate_auto_hide_seconds_accepts_valid_range() {
        assert_eq!(
            validate_auto_hide_seconds(&serde_json::json!(0)).unwrap(),
            0
        );
        assert_eq!(
            validate_auto_hide_seconds(&serde_json::json!(3)).unwrap(),
            3
        );
        assert_eq!(
            validate_auto_hide_seconds(&serde_json::json!(30)).unwrap(),
            30
        );
        assert_eq!(
            validate_auto_hide_seconds(&serde_json::json!(60)).unwrap(),
            60
        );
    }

    #[test]
    fn validate_auto_hide_seconds_rejects_out_of_range() {
        for bad in [1, 2, 61, 100] {
            let err = validate_auto_hide_seconds(&serde_json::json!(bad)).unwrap_err();
            assert_eq!(err.code, crate::error::ErrorCode::InvalidInput);
        }
    }

    #[test]
    fn validate_auto_hide_seconds_rejects_non_integer() {
        let bad_values = [
            serde_json::json!(-1),
            serde_json::json!(3.5),
            serde_json::json!("10"),
            serde_json::json!(true),
            serde_json::json!(null),
            serde_json::json!([10]),
        ];
        for v in bad_values {
            let err = validate_auto_hide_seconds(&v).unwrap_err();
            assert_eq!(err.code, crate::error::ErrorCode::InvalidInput);
        }
    }

    #[test]
    fn allowlist_rejects_attacker_keys() {
        // Keys an attacker would need to forge to hijack local STT are not
        // settable; whisper paths go through set_whisper_cpp_paths instead.
        assert!(!SETTABLE_KEYS.contains(&"whisper_cpp_binary_path"));
        assert!(!SETTABLE_KEYS.contains(&"whisper_cpp_model_path"));
        assert!(!SETTABLE_KEYS.contains(&"whisper_cpp_binary_token"));
        assert!(!SETTABLE_KEYS.contains(&"floating_widget_pos"));
        assert!(!SETTABLE_KEYS.contains(&"hotkey"));
        assert!(!SETTABLE_KEYS.contains(&"evil_setting"));
    }

    fn assert_invalid(key: &str, value: serde_json::Value) {
        let err = validate_setting_value(key, &value).unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::InvalidInput, "key {key}");
    }

    #[test]
    fn validate_setting_accepts_valid_enum_values() {
        for engine in [
            "groq",
            "elevenlabs",
            "deepgram",
            "openai",
            "custom_openai",
            "whisper_cpp",
        ] {
            assert!(
                validate_setting_value("stt_engine", &serde_json::json!(engine)).is_ok(),
                "stt_engine {engine}"
            );
        }
        for engine in ["off", "rule_based", "openai_compatible", "anthropic"] {
            assert!(
                validate_setting_value("llm_engine", &serde_json::json!(engine)).is_ok(),
                "llm_engine {engine}"
            );
        }
        for lang in ["en", "id"] {
            assert!(validate_setting_value("language", &serde_json::json!(lang)).is_ok());
        }
    }

    #[test]
    fn validate_setting_rejects_unknown_enum_values() {
        assert_invalid("stt_engine", serde_json::json!("whisper"));
        assert_invalid("stt_engine", serde_json::json!(42));
        assert_invalid("llm_engine", serde_json::json!("gpt"));
        assert_invalid("language", serde_json::json!("fr"));
        assert_invalid("language", serde_json::json!(null));
    }

    #[test]
    fn validate_setting_language_code_rules() {
        for ok in ["en", "id", "auto", "eng", "pt-BR", "zh_cn"] {
            assert!(
                validate_setting_value("stt_language", &serde_json::json!(ok)).is_ok(),
                "stt_language {ok}"
            );
        }
        for ok in ["en", "id", "pt-BR"] {
            assert!(
                validate_setting_value("translation_target", &serde_json::json!(ok)).is_ok(),
                "translation_target {ok}"
            );
        }
        // translation_target has no "auto" sentinel.
        assert_invalid("translation_target", serde_json::json!("auto"));
        for bad in ["english", "e", "EN", "en-US-extra", "en1"] {
            assert_invalid("stt_language", serde_json::json!(bad));
        }
    }

    #[test]
    fn validate_setting_active_mode_rules() {
        assert!(validate_setting_value("active_mode", &serde_json::json!("dictation")).is_ok());
        assert!(validate_setting_value("active_mode", &serde_json::json!("my-custom")).is_ok());
        assert_invalid("active_mode", serde_json::json!(""));
        assert_invalid("active_mode", serde_json::json!("   "));
        assert_invalid("active_mode", serde_json::json!(" custom:abc "));
        assert_invalid("active_mode", serde_json::json!("bad\nmode"));
        assert_invalid("active_mode", serde_json::json!("x".repeat(65)));
    }

    #[test]
    fn validate_setting_length_caps() {
        assert!(validate_setting_value("stt_model", &serde_json::json!("x".repeat(4096))).is_ok());
        assert_invalid("stt_model", serde_json::json!("x".repeat(4097)));
        assert_invalid("mic_device", serde_json::json!("x".repeat(4097)));
        assert_invalid("llm_model", serde_json::json!(123));
        // Serialized JSON over 64 KB is rejected for any key.
        assert_invalid("sound_cues", serde_json::json!("x".repeat(70 * 1024)));
    }

    #[test]
    fn validate_setting_whisper_threads_range() {
        assert!(validate_setting_value("whisper_cpp_threads", &serde_json::json!(1)).is_ok());
        assert!(validate_setting_value("whisper_cpp_threads", &serde_json::json!(32)).is_ok());
        assert_invalid("whisper_cpp_threads", serde_json::json!(0));
        assert_invalid("whisper_cpp_threads", serde_json::json!(33));
    }

    #[test]
    fn validate_setting_bool_keys_accept_booleans() {
        for key in ["auto_start", "auto_update"] {
            assert!(
                validate_setting_value(key, &serde_json::json!(true)).is_ok(),
                "{key} true"
            );
            assert!(
                validate_setting_value(key, &serde_json::json!(false)).is_ok(),
                "{key} false"
            );
        }
    }

    #[test]
    fn validate_setting_bool_keys_reject_non_booleans() {
        for key in ["auto_start", "auto_update"] {
            for bad in [
                serde_json::json!("yes"),
                serde_json::json!(1),
                serde_json::json!(0),
                serde_json::json!(null),
                serde_json::json!({}),
                serde_json::json!([]),
            ] {
                let err = validate_setting_value(key, &bad).unwrap_err();
                assert_eq!(err.code, crate::error::ErrorCode::InvalidInput, "key {key}");
            }
        }
    }

    #[test]
    fn non_bool_auto_start_is_rejected_before_persist() {
        // `update_setting` validates before `set_raw`; a non-bool must fail at
        // validation so it can never reach the store.
        let err = validate_setting_value("auto_start", &serde_json::json!("yes")).unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::InvalidInput);
    }

    #[test]
    fn encode_groq_api_key_rejects_non_string() {
        let key = [0u8; 32];
        let bad_values = [
            serde_json::json!(123),
            serde_json::json!(true),
            serde_json::json!(null),
            serde_json::json!({"key": "val"}),
            serde_json::json!(["abc"]),
        ];
        for v in bad_values {
            let err = encode_setting_value("groq_api_key", &v, &key).unwrap_err();
            assert_eq!(err.code, crate::error::ErrorCode::InvalidInput);
        }
    }

    #[test]
    fn encode_groq_api_key_allows_empty_and_valid_string() {
        let key = [0u8; 32];
        let empty = encode_setting_value("groq_api_key", &serde_json::json!(""), &key).unwrap();
        assert!(!empty.is_empty());

        let valid =
            encode_setting_value("groq_api_key", &serde_json::json!("gsk_test"), &key).unwrap();
        assert!(!valid.is_empty());
    }

    #[test]
    fn encode_groq_api_key_trims_whitespace_before_encrypting() {
        let key = [5u8; 32];
        let encoded =
            encode_setting_value("groq_api_key", &serde_json::json!("  key123  "), &key).unwrap();
        let stored: String = serde_json::from_str(&encoded).unwrap();
        let decrypted = crate::crypto::decrypt_api_key(&stored, &key).unwrap();
        assert_eq!(decrypted, "key123");
    }

    #[test]
    fn encode_groq_api_key_trims_whitespace_only_to_empty() {
        let key = [6u8; 32];
        let encoded =
            encode_setting_value("groq_api_key", &serde_json::json!("   "), &key).unwrap();
        let stored: String = serde_json::from_str(&encoded).unwrap();
        // Whitespace-only trims to empty, which encrypt_api_key stores as empty.
        assert_eq!(stored, "");
    }

    #[test]
    fn sanitize_settings_masks_key_and_sets_indicator() {
        let mut val = serde_json::json!({
            "groq_api_key": "enc:v1:secret",
            "language": "en"
        });
        sanitize_settings_for_frontend(&mut val);
        assert_eq!(val["groq_api_key"], "");
        assert_eq!(val["groq_api_key_set"], true);
        assert_eq!(val["language"], "en");

        let mut empty_val = serde_json::json!({
            "groq_api_key": "",
            "language": "en"
        });
        sanitize_settings_for_frontend(&mut empty_val);
        assert_eq!(empty_val["groq_api_key"], "");
        assert_eq!(empty_val["groq_api_key_set"], false);

        let mut missing_val = serde_json::json!({
            "language": "en"
        });
        sanitize_settings_for_frontend(&mut missing_val);
        assert_eq!(missing_val["groq_api_key"], "");
        assert_eq!(missing_val["groq_api_key_set"], false);
    }

    #[test]
    fn validate_setting_theme_accepts_valid_and_rejects_invalid() {
        for ok in ["dark", "light", "system"] {
            assert!(
                validate_setting_value("theme", &serde_json::json!(ok)).is_ok(),
                "theme {ok}"
            );
        }
        for bad in [
            serde_json::json!("sepia"),
            serde_json::json!(""),
            serde_json::json!(123),
            serde_json::json!(null),
        ] {
            assert_invalid("theme", bad);
        }
    }

    #[test]
    fn validate_setting_history_retention_days_rules() {
        for ok in [0, 7, 30, 90, 3650] {
            assert!(
                validate_setting_value("history_retention_days", &serde_json::json!(ok)).is_ok(),
                "retention {ok}"
            );
        }
        for bad in [
            serde_json::json!(-1),
            serde_json::json!(1),
            serde_json::json!(6),
            serde_json::json!(3651),
            serde_json::json!(30.5),
            serde_json::json!("abc"),
            serde_json::json!(null),
            serde_json::json!(true),
        ] {
            assert_invalid("history_retention_days", bad);
        }
    }

    #[test]
    fn validate_setting_onboarding_resume_step_rules() {
        for ok in [
            serde_json::json!(null),
            serde_json::json!(""),
            serde_json::json!("welcome"),
            serde_json::json!("quick_settings"),
            serde_json::json!("microphone"),
            serde_json::json!("stt_setup"),
            serde_json::json!("data_directory"),
            serde_json::json!("hotkey"),
            serde_json::json!("smoke_test"),
            serde_json::json!("complete"),
        ] {
            assert!(
                validate_setting_value("onboarding_resume_step", &ok).is_ok(),
                "resume step {ok}"
            );
        }
        for bad in [
            serde_json::json!("evil"),
            serde_json::json!("step_99"),
            serde_json::json!(123),
            serde_json::json!(true),
        ] {
            assert_invalid("onboarding_resume_step", bad);
        }
    }
}
