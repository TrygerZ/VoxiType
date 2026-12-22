import "@testing-library/jest-dom/vitest";

import { beforeEach, vi } from "vitest";

import { resetPlatformCache } from "../lib/usePlatform";

const webviewOnDragDropEvent = vi.fn().mockResolvedValue(() => undefined);

vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: vi.fn(() => ({
    onDragDropEvent: webviewOnDragDropEvent,
  })),
}));

vi.mock("../lib/tauri", () => ({
  formatTauriError: (error: unknown) => {
    if (error instanceof Error) return error.message;
    if (error && typeof error === "object" && "message" in error) {
      return String((error as { message: unknown }).message);
    }
    return String(error);
  },
  errorCode: (error: unknown) => {
    if (error && typeof error === "object" && "code" in error && typeof error.code === "string") {
      return error.code;
    }
    return undefined;
  },
  startRecording: vi.fn().mockResolvedValue(undefined),
  stopRecording: vi.fn().mockResolvedValue(undefined),
  getAppInfo: vi.fn().mockResolvedValue({ name: "VoxiType", version: "0.0.0", tauri: "2" }),
  checkUpdates: vi.fn().mockResolvedValue({
    available: false,
    current_version: "0.0.0",
    latest_version: "0.0.0",
    notes: "",
    url: "",
  }),
  openUrl: vi.fn().mockResolvedValue(undefined),
  getPlatform: vi.fn().mockResolvedValue("windows"),
  getSettings: vi.fn().mockResolvedValue({}),
  updateSetting: vi.fn().mockResolvedValue(undefined),
  setWhisperCppPaths: vi.fn().mockResolvedValue(undefined),
  testGroqApi: vi.fn().mockResolvedValue(undefined),
  testSttProvider: vi.fn().mockResolvedValue(undefined),
  testLlmProvider: vi.fn().mockResolvedValue(undefined),
  fetchLlmModels: vi.fn().mockResolvedValue([]),
  testWhisperCpp: vi.fn().mockResolvedValue(undefined),
  setHotkey: vi.fn().mockResolvedValue(undefined),
  getMicrophones: vi.fn().mockResolvedValue([]),
  setMicMeter: vi.fn().mockResolvedValue(undefined),
  onEvent: vi.fn().mockResolvedValue(() => undefined),
  invoke: vi.fn().mockResolvedValue(undefined),
  getDataDirectory: vi.fn().mockResolvedValue({
    active: "/default/app/data",
    default: "/default/app/data",
    pending: null,
    lastError: null,
  }),
  pickDataDirectory: vi.fn().mockResolvedValue(null),
  setDataDirectory: vi.fn().mockResolvedValue(undefined),
  restrictDataDirectory: vi.fn().mockResolvedValue(undefined),
  restartApp: vi.fn().mockResolvedValue(undefined),
  setFloatingWidgetEnabled: vi.fn().mockResolvedValue(undefined),
  revealFloatingWidget: vi.fn().mockResolvedValue(undefined),
  resetWidgetIdleTimer: vi.fn().mockResolvedValue(undefined),
  ackWidgetHide: vi.fn().mockResolvedValue(undefined),
  ackWidgetReveal: vi.fn().mockResolvedValue(undefined),
  getDictionary: vi.fn().mockResolvedValue([]),
  addDictionaryWord: vi.fn().mockResolvedValue(undefined),
  updateDictionaryWord: vi.fn().mockResolvedValue(undefined),
  deleteDictionaryWord: vi.fn().mockResolvedValue(undefined),
  setDictionaryActive: vi.fn().mockResolvedValue(undefined),
  getHistory: vi.fn().mockResolvedValue([]),
  searchHistory: vi.fn().mockResolvedValue([]),
  deleteHistory: vi.fn().mockResolvedValue(undefined),
  clearHistory: vi.fn().mockResolvedValue(undefined),
  pinHistory: vi.fn().mockResolvedValue(undefined),
  reInject: vi.fn().mockResolvedValue(undefined),
  getSnippets: vi.fn().mockResolvedValue([]),
  addSnippet: vi.fn().mockResolvedValue(undefined),
  setSnippetActive: vi.fn().mockResolvedValue(undefined),
  deleteSnippet: vi.fn().mockResolvedValue(undefined),
  getPerAppModes: vi.fn().mockResolvedValue([]),
  setPerAppMode: vi.fn().mockResolvedValue(undefined),
  deletePerAppMode: vi.fn().mockResolvedValue(undefined),
  getActiveApp: vi.fn().mockResolvedValue(null),
  listRunningApps: vi.fn().mockResolvedValue([]),
  getCustomModes: vi.fn().mockResolvedValue([]),
  createCustomMode: vi.fn().mockResolvedValue(undefined),
  updateCustomMode: vi.fn().mockResolvedValue(undefined),
  deleteCustomMode: vi.fn().mockResolvedValue(undefined),
  testCustomModePrompt: vi.fn().mockResolvedValue(""),
  pickAudioFiles: vi.fn().mockResolvedValue([]),
  registerDroppedAudioFiles: vi.fn().mockResolvedValue([]),
  removeQueuedAudioFile: vi.fn().mockResolvedValue(undefined),
  clearQueuedAudioFiles: vi.fn().mockResolvedValue(undefined),
  transcribeFile: vi.fn().mockResolvedValue(undefined),
  cancelFileTranscription: vi.fn().mockResolvedValue(undefined),
  pickExportDirectory: vi.fn().mockResolvedValue(null),
  exportTranscripts: vi.fn().mockResolvedValue([]),
  getUsageStats: vi.fn().mockResolvedValue({
    total_words: 0,
    total_duration_ms: 0,
    total_sessions: 0,
  }),
  getOfflineCatalog: vi.fn().mockResolvedValue({
    mode: "byo_cli",
    server_running: false,
    server_port: null,
    active_runtime_id: null,
    active_model_id: null,
    runtimes: [],
    models: [],
  }),
  downloadOfflineItem: vi.fn().mockResolvedValue(undefined),
  cancelOfflineDownload: vi.fn().mockResolvedValue(undefined),
  deleteOfflineItem: vi.fn().mockResolvedValue(undefined),
  activateOfflineItem: vi.fn().mockResolvedValue(undefined),
  stopWhisperServer: vi.fn().mockResolvedValue(undefined),
}));

beforeEach(() => {
  resetPlatformCache();
});
