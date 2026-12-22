// Core app state shared across frontend and backend events.

export type AppStateEnum = "idle" | "recording" | "processing" | "error";

export interface DeviceInfo {
  id: string;
  name: string;
  is_default: boolean;
}

export interface TranscriptSegment {
  start_ms: number;
  end_ms: number;
  text: string;
  raw_text?: string | null;
  speaker?: string | null;
}

export interface CustomMode {
  id: string;
  name: string;
  prompt: string;
  icon: string;
  default_language?: string | null;
  sort_order: number;
  created_at: string;
  updated_at: string;
}

export interface CustomModeInput {
  name: string;
  prompt: string;
  icon: string;
  default_language?: string | null;
}

export interface TranscriptionEntry {
  id: string;
  created_at: string;
  text_raw: string;
  text_formatted: string;
  source_lang: string;
  target_lang?: string | null;
  mode: string;
  stt_engine: string;
  stt_confidence?: number | null;
  llm_engine?: string | null;
  duration_ms?: number | null;
  word_count: number;
  character_count: number;
  is_pinned: boolean;
  app_context?: string | null;
  segments?: TranscriptSegment[] | null;
}

export interface HistoryFilter {
  mode?: string | null;
  source_lang?: string | null;
  pinned_only?: boolean | null;
  limit?: number | null;
  offset?: number | null;
}

export interface DictionaryEntry {
  id: string;
  word: string;
  pronunciation?: string | null;
  category: string;
  replacement?: string | null;
  language: string;
  usage_count: number;
  is_active: boolean;
}

export interface AppInfo {
  name: string;
  version: string;
  tauri: string;
  platform?: string;
  is_wayland?: boolean;
  data_dir?: string;
  db_path?: string;
}

export interface Snippet {
  id: string;
  name: string;
  trigger_phrase: string;
  content: string;
  category?: string | null;
  mode?: string | null;
  usage_count: number;
  is_active: boolean;
}

export interface UsageStats {
  total_words: number;
  total_duration_ms: number;
  total_sessions: number;
}

export type SttEngineId =
  | "groq"
  | "elevenlabs"
  | "deepgram"
  | "openai"
  | "custom_openai"
  | "whisper_cpp";

export type LlmEngineId =
  | "off"
  | "rule_based"
  | "openai_compatible"
  | "anthropic";

export type LlmProviderPresetId =
  | "groq"
  | "openai"
  | "gemini"
  | "openrouter"
  | "deepseek"
  | "mistral"
  | "cerebras"
  | "custom_cloud"
  | "local_ollama"
  | "local_lm_studio"
  | "local_llama_server"
  | "custom_local"
  | "anthropic";

export type SttLanguageId = string;

export interface FileTranscriptionRequest {
  path: string;
  stt_engine: SttEngineId;
  language: SttLanguageId;
  /** null skips LLM formatting. */
  llm_engine: LlmEngineId | null;
  mode?: string | null;
  include_timestamps?: boolean;
  apply_dictionary: boolean;
}

/** A stage that finished only partially. For STT, `count` is chunks done
 *  before the failure; for LLM cleanup, `count` is segments left raw. */
export interface StageIssue {
  count: number;
  total: number;
  reason: string;
}

export interface FileTranscriptionResult {
  id: string;
  text: string;
  word_count: number;
  duration_ms: number;
  segments?: TranscriptSegment[] | null;
  stt_issue: StageIssue | null;
  llm_issue: StageIssue | null;
}

export type TranscriptExportFormat =
  | "txt"
  | "docx"
  | "pdf"
  | "srt"
  | "vtt"
  | "md"
  | "json";

export interface TranscriptExportItem {
  /** Audio file path; the export is named after its file name. */
  source_path: string;
  text: string;
  segments?: TranscriptSegment[] | null;
  duration_ms?: number | null;
  language?: string | null;
  include_timestamps?: boolean;
}

export interface PerAppMode {
  id: number;
  app_process_name: string;
  app_display_name?: string | null;
  mode_id: string;
}

export interface UpdateInfo {
  available: boolean;
  current_version: string;
  latest_version: string;
  notes: string;
  url: string;
}

export type ThemePreference = "dark" | "light" | "system";

export type OfflineAccelerator = "cpu" | "cuda" | "vulkan" | "metal";

export type OfflineItemKind = "runtime" | "model";

export type WhisperCppMode = "managed_server" | "byo_cli";

export interface OfflineModelInfo {
  id: string;
  name: string;
  filename: string;
  size_bytes: number;
  ram_mb: number;
  quantization: string;
  recommended: boolean;
  installed: boolean;
  partial_bytes: number;
  active: boolean;
}

export interface OfflineRuntimeInfo {
  id: string;
  name: string;
  platform: string;
  accelerator: OfflineAccelerator;
  version: string;
  size_bytes: number;
  installed: boolean;
  partial_bytes: number;
  active: boolean;
  available_for_platform: boolean;
}

export interface OfflineCatalogStatus {
  mode: WhisperCppMode;
  server_running: boolean;
  server_port: number | null;
  active_runtime_id: string | null;
  active_model_id: string | null;
  runtimes: OfflineRuntimeInfo[];
  models: OfflineModelInfo[];
}

// Settings is a flat key->value map (values are JSON).
export interface KnownSettings {
  theme?: ThemePreference;
  history_retention_days?: number;
  onboarding_resume_step?: string | null;
  groq_api_key?: string;
  groq_api_key_set?: boolean;
  elevenlabs_api_key?: string;
  elevenlabs_api_key_set?: boolean;
  deepgram_api_key?: string;
  deepgram_api_key_set?: boolean;
  openai_api_key?: string;
  openai_api_key_set?: boolean;
  custom_stt_api_key?: string;
  custom_stt_api_key_set?: boolean;
  anthropic_api_key?: string;
  anthropic_api_key_set?: boolean;
  gemini_api_key?: string;
  gemini_api_key_set?: boolean;
  openrouter_api_key?: string;
  openrouter_api_key_set?: boolean;
  deepseek_api_key?: string;
  deepseek_api_key_set?: boolean;
  mistral_api_key?: string;
  mistral_api_key_set?: boolean;
  cerebras_api_key?: string;
  cerebras_api_key_set?: boolean;
  custom_llm_api_key?: string;
  custom_llm_api_key_set?: boolean;
  groq_llm_api_key?: string;
  groq_llm_api_key_set?: boolean;
  openai_llm_api_key?: string;
  openai_llm_api_key_set?: boolean;
  stt_engine?: string;
  stt_model?: string;
  stt_language?: string;
  custom_stt_base_url?: string;
  hotwords_on_auto_all?: boolean;
  whisper_cpp_binary_path?: string;
  whisper_cpp_model_path?: string;
  whisper_cpp_threads?: number;
  whisper_cpp_mode?: WhisperCppMode;
  whisper_server_idle_unload_minutes?: number;
  whisper_server_runtime_id?: string;
  whisper_server_model_id?: string;
  whisper_server_binary_path?: string;
  whisper_server_model_path?: string;
  llm_engine?: string;
  llm_provider?: LlmProviderPresetId | string;
  llm_base_url?: string;
  llm_reuse_stt_key?: boolean;
  llm_model?: string;
  active_mode?: string;
  language?: string;
  sound_cues?: boolean;
  translation_enabled?: boolean;
  translation_target?: string;
  command_mode?: boolean;
  telemetry?: boolean;
  per_app_mode?: boolean;
  floating_widget?: boolean;
  floating_widget_auto_hide_seconds?: number;
  floating_widget_pos?: { x: number; y: number } | null;
  onboarding_completed?: boolean;
  auto_start?: boolean;
  auto_update?: boolean;
  mic_device?: string;
  hotkey?: unknown;
  /** Backend-written: true when the global hotkey failed to register at startup. */
  hotkey_unavailable?: boolean;
}

export type Settings = KnownSettings & Record<string, unknown>;
