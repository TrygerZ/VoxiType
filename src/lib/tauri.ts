// Thin typed wrappers around Tauri invoke/listen.

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/** Extract a human-readable message from Tauri IPC errors (which are plain
 *  objects, not Error instances). */
export function formatTauriError(err: unknown): string {
  if (err instanceof Error) return err.message;
  if (err && typeof err === "object" && "message" in err) {
    return String((err as { message: unknown }).message);
  }
  return String(err);
}

/** Extract the typed ErrorCode from a Tauri IPC error, or undefined when the
 *  rejection carries none. */
export function errorCode(err: unknown): string | undefined {
  if (!err || typeof err !== "object" || !("code" in err)) {
    return undefined;
  }
  const code = err.code;
  return typeof code === "string" ? code : undefined;
}
import type {
  AppInfo,
  CustomMode,
  CustomModeInput,
  DeviceInfo,
  DictionaryEntry,
  FileTranscriptionRequest,
  FileTranscriptionResult,
  HistoryFilter,
  LlmEngineId,
  OfflineCatalogStatus,
  OfflineItemKind,
  PerAppMode,
  Snippet,
  SttEngineId,
  TranscriptExportFormat,
  TranscriptExportItem,
  TranscriptionEntry,
  UpdateInfo,
  UsageStats,
} from "../types/app";

// --- Recording ---
export const startRecording = () => invoke<void>("start_recording");
export const stopRecording = () => invoke<void>("stop_recording");

// --- Settings ---
export const getSettings = () => invoke<Record<string, unknown>>("get_settings");
export const updateSetting = (key: string, value: unknown) =>
  invoke<void>("update_setting", { key, value });
export const setFloatingWidgetEnabled = (enabled: boolean) =>
  invoke<void>("set_floating_widget_enabled", { enabled });
export const resetWidgetIdleTimer = () =>
  invoke<void>("reset_widget_idle_timer");
export const ackWidgetHide = (id: number) =>
  invoke<void>("ack_widget_hide", { id });
export const ackWidgetReveal = (id: number) =>
  invoke<void>("ack_widget_reveal", { id });

// Signal the backend that the floating page mounted so it can re-sync the
// pipeline state. Window visibility is driven by the backend page-load hook
// (see overlay::reveal_if_enabled).
export const revealFloatingWidget = () =>
  invoke<void>("reveal_floating_widget");

// --- History ---
export const getHistory = (filter?: HistoryFilter) =>
  invoke<TranscriptionEntry[]>("get_history", { filter });
export const searchHistory = (query: string, filter?: HistoryFilter) =>
  invoke<TranscriptionEntry[]>("search_history", { query, filter });
export const deleteHistory = (id: string) =>
  invoke<void>("delete_history", { id });
export const clearHistory = (keepPinned = true) =>
  invoke<number>("clear_history", { keepPinned });
export const pinHistory = (id: string, pinned: boolean) =>
  invoke<void>("pin_history", { id, pinned });
export const reInject = (id: string) => invoke<void>("re_inject", { id });
export const exportHistory = (format: "json" | "csv") =>
  invoke<string>("export_history", { format });

// --- Dictionary ---
export const getDictionary = () =>
  invoke<DictionaryEntry[]>("get_dictionary");
export const addDictionaryWord = (entry: DictionaryEntry) =>
  invoke<void>("add_dictionary_word", { entry });
export const updateDictionaryWord = (entry: DictionaryEntry) =>
  invoke<void>("update_dictionary_word", { entry });
export const setDictionaryActive = (id: string, active: boolean) =>
  invoke<void>("set_dictionary_active", { id, active });
export const deleteDictionaryWord = (id: string) =>
  invoke<void>("delete_dictionary_word", { id });
export const exportDictionary = () => invoke<string>("export_dictionary");
export const importDictionary = (data: string) =>
  invoke<number>("import_dictionary", { data });

// --- Snippets ---
export const getSnippets = () => invoke<Snippet[]>("get_snippets");
export const addSnippet = (snippet: Snippet) =>
  invoke<void>("add_snippet", { snippet });
export const setSnippetActive = (id: string, active: boolean) =>
  invoke<void>("set_snippet_active", { id, active });
export const deleteSnippet = (id: string) =>
  invoke<void>("delete_snippet", { id });

// --- Per-App Modes ---
export const getPerAppModes = () =>
  invoke<PerAppMode[]>("get_per_app_modes");
export const setPerAppMode = (mapping: PerAppMode) =>
  invoke<void>("set_per_app_mode", { mapping });
export const deletePerAppMode = (id: number) =>
  invoke<void>("delete_per_app_mode", { id });
export const getActiveApp = () => invoke<string | null>("get_active_app");
export const listRunningApps = () => invoke<string[]>("list_running_apps");

// --- Custom Formatting Modes ---
export const getCustomModes = () => invoke<CustomMode[]>("get_custom_modes");
export const createCustomMode = (input: CustomModeInput) =>
  invoke<CustomMode>("create_custom_mode", { input });
export const updateCustomMode = (id: string, input: CustomModeInput) =>
  invoke<CustomMode>("update_custom_mode", { id, input });
export const deleteCustomMode = (id: string) =>
  invoke<void>("delete_custom_mode", { id });
export const testCustomModePrompt = (
  prompt: string,
  sampleText: string,
  language: string,
) =>
  invoke<string>("test_custom_mode_prompt", {
    prompt,
    sampleText,
    language,
  });

// --- System ---
export const getMicrophones = () => invoke<DeviceInfo[]>("get_microphones");
// Onboarding microphone level meter: streams `audio_level` outside Recording.
// Refused by the backend while a recording or processing is active.
export const setMicMeter = (enabled: boolean, device: string | null) =>
  invoke<void>("set_mic_meter", { enabled, device });
export const getAppInfo = () => invoke<AppInfo>("get_app_info");

/** The host OS as reported by the backend, or "unknown" before it loads. */
export async function getPlatform(): Promise<string> {
  try {
    const info = await getAppInfo();
    return info.platform ?? "unknown";
  } catch {
    return "unknown";
  }
}
export const checkUpdates = () => invoke<UpdateInfo>("check_updates");

// --- Hotkey ---
export const setHotkey = (key: string, mode: string) =>
  invoke<void>("set_hotkey", { key, mode });

// --- System Utilities ---
export const openUrl = (url: string) =>
  invoke<void>("open_url", { url });
export const pickSetupFile = (kind: "whisper_binary" | "whisper_model") =>
  invoke<string | null>("pick_setup_file", { kind });
export interface DataDirectoryStatus {
  active: string;
  default: string;
  pending: string | null;
  lastError: string | null;
}

export const pickDataDirectory = () =>
  invoke<string | null>("pick_data_directory");
export const setDataDirectory = (path: string) =>
  invoke<void>("set_data_directory", { path });
// Fails with DataDirectoryAcl when the folder grants write access to another
// local account. The caller asks the user, then retries through this command,
// which restricts the folder to the current user and writes the marker.
export const restrictDataDirectory = (path: string) =>
  invoke<void>("restrict_data_directory", { path });
export const getDataDirectory = () =>
  invoke<DataDirectoryStatus>("get_data_directory");
// restart_app refuses (WorkInProgress) while a job or recording is active
// unless force is true; the caller confirms with the user first.
export const restartApp = (force = false) =>
  invoke<void>("restart_app", { force });

// Whisper.cpp paths are gated backend-side: only paths previously returned
// by pickSetupFile are accepted (see set_whisper_cpp_paths in commands/misc).
export const setWhisperCppPaths = (
  binaryPath: string | null,
  modelPath: string | null,
) => invoke<void>("set_whisper_cpp_paths", { binaryPath, modelPath });

// --- Providers & Connection Tests ---
export interface TestSttProviderParams {
  provider: SttEngineId;
  apiKey?: string | null;
  baseUrl?: string | null;
  model?: string | null;
}

export const testSttProvider = (params: TestSttProviderParams) =>
  invoke<void>("test_stt_provider", {
    provider: params.provider,
    apiKey: params.apiKey ?? null,
    baseUrl: params.baseUrl ?? null,
    model: params.model ?? null,
  });

export interface TestLlmProviderParams {
  engine: LlmEngineId;
  provider: string;
  model: string;
  apiKey?: string | null;
  baseUrl?: string | null;
  reuseSttKey?: boolean | null;
}

export const testLlmProvider = (params: TestLlmProviderParams) =>
  invoke<void>("test_llm_provider", {
    engine: params.engine,
    provider: params.provider,
    apiKey: params.apiKey ?? null,
    baseUrl: params.baseUrl ?? null,
    model: params.model,
    reuseSttKey: params.reuseSttKey ?? null,
  });

export interface FetchLlmModelsParams {
  engine: LlmEngineId;
  provider: string;
  apiKey?: string | null;
  baseUrl?: string | null;
  reuseSttKey?: boolean | null;
}

export const fetchLlmModels = (params: FetchLlmModelsParams) =>
  invoke<string[]>("fetch_llm_models", {
    engine: params.engine,
    provider: params.provider,
    apiKey: params.apiKey ?? null,
    baseUrl: params.baseUrl ?? null,
    reuseSttKey: params.reuseSttKey ?? null,
  });

export const testGroqApi = (key?: string | null) =>
  invoke<void>("test_groq_api", { apiKey: key ?? null });
export const testWhisperCpp = (
  binaryPath: string,
  modelPath: string,
  language: string,
  threads: number,
) =>
  invoke<void>("test_whisper_cpp", {
    binaryPath,
    modelPath,
    language,
    threads,
  });

// --- Stats ---
export const getUsageStats = () => invoke<UsageStats>("get_usage_stats");

// --- File transcription ---
// transcribe_file only accepts paths from pickAudioFiles or registerDroppedAudioFiles.
export const pickAudioFiles = () => invoke<string[]>("pick_audio_files");
export const registerDroppedAudioFiles = (paths: string[]) =>
  invoke<string[]>("register_dropped_audio_files", { paths });
export const removeQueuedAudioFile = (path: string) =>
  invoke<void>("remove_queued_audio_file", { path });
export const clearQueuedAudioFiles = () =>
  invoke<void>("clear_queued_audio_files");
export const transcribeFile = (request: FileTranscriptionRequest) =>
  invoke<FileTranscriptionResult>("transcribe_file", { request });
export const cancelFileTranscription = () =>
  invoke<void>("cancel_file_transcription");
// export_transcripts only writes into the latest pickExportDirectory result.
export const pickExportDirectory = () =>
  invoke<string | null>("pick_export_directory");
export const exportTranscripts = (
  directory: string,
  format: TranscriptExportFormat,
  items: TranscriptExportItem[],
) => invoke<string[]>("export_transcripts", { directory, format, items });

// --- Offline Model & Runtime Manager ---
export const getOfflineCatalog = () =>
  invoke<OfflineCatalogStatus>("get_offline_catalog");
export const downloadOfflineItem = (kind: OfflineItemKind, id: string) =>
  invoke<void>("download_offline_item", { kind, id });
export const cancelOfflineDownload = () =>
  invoke<void>("cancel_offline_download");
export const deleteOfflineItem = (kind: OfflineItemKind, id: string) =>
  invoke<void>("delete_offline_item", { kind, id });
export const activateOfflineItem = (kind: OfflineItemKind, id: string) =>
  invoke<void>("activate_offline_item", { kind, id });
export const stopWhisperServer = () => invoke<void>("stop_whisper_server");

// --- Events ---
export function onEvent<T>(
  event: string,
  handler: (payload: T) => void,
): Promise<UnlistenFn> {
  return listen<T>(event, (e) => handler(e.payload));
}
