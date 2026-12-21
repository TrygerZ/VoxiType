//! Custom formatting mode CRUD and prompt-test IPC commands.

use tauri::State;

use super::runtime::llm_configs_from_settings;
use super::runtime::SettingsSnapshot;
use crate::error::AppError;
use crate::llm::anthropic::AnthropicLlm;
use crate::llm::openai_compat::OpenAiCompatibleLlm;
use crate::llm::{LlmFormatter, LlmMode};
use crate::storage::{
    CustomMode, CustomModeInput, CustomModeRepository, MAX_CUSTOM_MODE_PROMPT_LEN,
};
use crate::AppStateInner;

const MAX_TEST_SAMPLE_TEXT_LEN: usize = 4000;
const MAX_TEST_LANGUAGE_LEN: usize = 16;
const PROMPT_TEST_DISABLED_MSG: &str = "AI Formatting is currently Off or Rule-Based. Enable an OpenAI-Compatible or Anthropic LLM in Settings to test custom prompts.";

#[tauri::command]
pub fn get_custom_modes(
    state: State<'_, AppStateInner>,
) -> std::result::Result<Vec<CustomMode>, AppError> {
    CustomModeRepository::new(&state.db).get_all()
}

#[tauri::command]
pub fn create_custom_mode(
    state: State<'_, AppStateInner>,
    input: CustomModeInput,
) -> std::result::Result<CustomMode, AppError> {
    CustomModeRepository::new(&state.db).create(&input)
}

#[tauri::command]
pub fn update_custom_mode(
    state: State<'_, AppStateInner>,
    id: String,
    input: CustomModeInput,
) -> std::result::Result<CustomMode, AppError> {
    CustomModeRepository::new(&state.db).update(&id, &input)
}

#[tauri::command]
pub fn delete_custom_mode(
    state: State<'_, AppStateInner>,
    id: String,
) -> std::result::Result<(), AppError> {
    CustomModeRepository::new(&state.db).delete(&id)
}

#[tauri::command]
pub async fn test_custom_mode_prompt(
    state: State<'_, AppStateInner>,
    prompt: String,
    sample_text: String,
    language: String,
) -> std::result::Result<String, AppError> {
    test_custom_mode_prompt_inner(&state, &prompt, &sample_text, &language).await
}

fn validate_prompt_test_inputs(
    prompt: &str,
    sample_text: &str,
    language: &str,
) -> std::result::Result<(), AppError> {
    super::check_non_empty("prompt", prompt)?;
    super::check_len("prompt", prompt.trim(), MAX_CUSTOM_MODE_PROMPT_LEN)?;
    super::check_non_empty("sample_text", sample_text)?;
    super::check_len("sample_text", sample_text.trim(), MAX_TEST_SAMPLE_TEXT_LEN)?;
    let lang = language.trim();
    super::check_len("language", lang, MAX_TEST_LANGUAGE_LEN)?;
    if lang.chars().any(char::is_control) {
        return Err(AppError::invalid_input(
            "Field 'language' must not contain control characters",
        ));
    }
    Ok(())
}

fn build_direct_llm_formatter(
    state: &AppStateInner,
    settings: &SettingsSnapshot,
) -> std::result::Result<Box<dyn LlmFormatter>, AppError> {
    match settings.string("llm_engine", "off").as_str() {
        "off" | "rule_based" => Err(AppError::invalid_input(PROMPT_TEST_DISABLED_MSG)),
        "openai_compatible" => {
            let (openai_compat, _) = llm_configs_from_settings(state, settings)?;
            Ok(Box::new(OpenAiCompatibleLlm::new(openai_compat)?))
        }
        "anthropic" => {
            let (_, anthropic) = llm_configs_from_settings(state, settings)?;
            Ok(Box::new(AnthropicLlm::new(anthropic)?))
        }
        other => Err(AppError::invalid_input(format!(
            "Unknown llm_engine '{other}'"
        ))),
    }
}

pub(crate) async fn test_custom_mode_prompt_inner(
    state: &AppStateInner,
    prompt: &str,
    sample_text: &str,
    language: &str,
) -> std::result::Result<String, AppError> {
    validate_prompt_test_inputs(prompt, sample_text, language)?;
    let settings = SettingsSnapshot::load(&state.db)?;
    let formatter = build_direct_llm_formatter(state, &settings)?;
    let resolved_lang = match language.trim() {
        "" => "auto",
        lang => lang,
    };
    let mode = LlmMode::Custom(prompt.trim().to_string());
    formatter
        .format(sample_text.trim(), &mode, resolved_lang)
        .await
}
