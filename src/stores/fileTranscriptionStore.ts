import { create } from "zustand";
import type { UnlistenFn } from "@tauri-apps/api/event";
import {
  cancelFileTranscription,
  clearQueuedAudioFiles,
  errorCode,
  exportTranscripts,
  formatTauriError,
  onEvent,
  pickAudioFiles,
  pickExportDirectory,
  registerDroppedAudioFiles,
  removeQueuedAudioFile,
  transcribeFile,
} from "../lib/tauri";
import { t } from "../lib/i18n";
import { findLanguage } from "../lib/languages";
import { formatCustomModeId, parseCustomModeId } from "../lib/modeTemplates";
import { getSttProvider } from "../lib/providers";
import { toast } from "../components/ui/Toast";
import { useHistoryStore } from "./historyStore";
import type {
  FileTranscriptionRequest,
  FileTranscriptionResult,
  LlmEngineId,
  SttEngineId,
  SttLanguageId,
  TranscriptExportFormat,
} from "../types/app";
import type { FileTranscriptionProgressEvent } from "../types/events";

type BatchStatus = "idle" | "running" | "cancelling";
export type ItemStatus = "queued" | "running" | "done" | "error" | "cancelled";
export type FileLlmEngineId = "openai_compatible" | "anthropic" | "rule_based";
export type FileJobOptions = Omit<FileTranscriptionRequest, "path">;

export function normalizeSttEngine(value: unknown): SttEngineId {
  if (typeof value === "string") {
    const provider = getSttProvider(value);
    if (provider) return provider.id;
  }
  return "groq";
}

export function normalizeFileLlmEngine(value: unknown): FileLlmEngineId | null {
  if (value === null || value === undefined || value === "" || value === "off") {
    return null;
  }
  if (value === "openai_compatible" || value === "ollama" || value === "groq") {
    return "openai_compatible";
  }
  if (value === "anthropic" || value === "rule_based") {
    return value;
  }
  return null;
}

export function resolveEnabledLlmEngine(value: unknown): FileLlmEngineId {
  return normalizeFileLlmEngine(value) ?? "openai_compatible";
}

export function normalizeFileLanguage(value: unknown): SttLanguageId {
  if (typeof value !== "string") return "auto";
  const normalized = value.trim().toLowerCase();
  if (normalized === "auto") return "auto";
  if (findLanguage(normalized)) return normalized;
  return "auto";
}

const BUILT_IN_FILE_MODES = new Set(["dictation", "message", "email"]);

export function normalizeFileMode(value: unknown): string {
  if (typeof value !== "string") return "dictation";
  const trimmed = value.trim();
  if (BUILT_IN_FILE_MODES.has(trimmed)) return trimmed;
  const customId = parseCustomModeId(trimmed);
  if (customId && customId.trim().length > 0) {
    return formatCustomModeId(customId.trim());
  }
  return "dictation";
}

function normalizeOptions(options: FileJobOptions): FileJobOptions {
  return {
    stt_engine: normalizeSttEngine(options.stt_engine),
    language: normalizeFileLanguage(options.language),
    llm_engine: normalizeFileLlmEngine(options.llm_engine),
    mode: normalizeFileMode(options.mode),
    include_timestamps: Boolean(options.include_timestamps),
    apply_dictionary: Boolean(options.apply_dictionary),
  };
}

function normalizeOptionsPatch(
  current: FileJobOptions,
  patch: Partial<FileJobOptions>,
): FileJobOptions {
  return {
    stt_engine:
      patch.stt_engine !== undefined
        ? normalizeSttEngine(patch.stt_engine)
        : current.stt_engine,
    language:
      patch.language !== undefined
        ? normalizeFileLanguage(patch.language)
        : current.language,
    llm_engine:
      patch.llm_engine !== undefined
        ? normalizeFileLlmEngine(patch.llm_engine as LlmEngineId | null)
        : current.llm_engine,
    mode:
      patch.mode !== undefined
        ? normalizeFileMode(patch.mode)
        : normalizeFileMode(current.mode),
    include_timestamps:
      patch.include_timestamps !== undefined
        ? Boolean(patch.include_timestamps)
        : Boolean(current.include_timestamps),
    apply_dictionary:
      patch.apply_dictionary !== undefined
        ? Boolean(patch.apply_dictionary)
        : current.apply_dictionary,
  };
}

export interface FileItem {
  path: string;
  status: ItemStatus;
  progress: FileTranscriptionProgressEvent | null;
  result: FileTranscriptionResult | null;
  error: string | null;
  /** Epoch ms; drive the per-file timer. */
  startedAt: number | null;
  finishedAt: number | null;
}

const CANCELLED_CODE = "Cancelled";
const MAX_BATCH_FILES = 20;

const queuedItem = (path: string): FileItem => ({
  path,
  status: "queued",
  progress: null,
  result: null,
  error: null,
  startedAt: null,
  finishedAt: null,
});

function mergeIncomingPaths(
  existing: FileItem[],
  incoming: string[],
): { nextItems: FileItem[]; addedCount: number } {
  const seen = new Set(existing.map((item) => item.path));
  const toAdd: FileItem[] = [];
  let duplicateCount = 0;
  let limitReached = false;

  for (const path of incoming) {
    if (seen.has(path)) {
      duplicateCount += 1;
      continue;
    }
    if (existing.length + toAdd.length >= MAX_BATCH_FILES) {
      limitReached = true;
      break;
    }
    seen.add(path);
    toAdd.push(queuedItem(path));
  }

  if (duplicateCount > 0) {
    toast(t("file.duplicates_skipped", { count: duplicateCount }), "info");
  }
  if (limitReached) {
    toast(t("file.queue_limit_reached", { max: MAX_BATCH_FILES }), "info");
  }

  return {
    nextItems: toAdd.length > 0 ? [...existing, ...toAdd] : existing,
    addedCount: toAdd.length,
  };
}

// Lives in a store (not component state) so a running batch's options,
// progress, and results survive navigating away from the panel.
interface FileTranscriptionStore {
  items: FileItem[];
  /** null until the panel seeds it from the user's settings. */
  options: FileJobOptions | null;
  picking: boolean;
  status: BatchStatus;
  /** True after a user-initiated cancel, so the panel can say so neutrally. */
  cancelled: boolean;
  exportFormat: TranscriptExportFormat;
  exportIncludeTimestamps: boolean;
  exporting: boolean;
  setOptions: (patch: Partial<FileJobOptions>) => void;
  initOptions: (defaults: FileJobOptions) => void;
  setExportFormat: (format: TranscriptExportFormat) => void;
  setExportIncludeTimestamps: (include: boolean) => void;
  pick: () => Promise<void>;
  addDroppedPaths: (paths: string[]) => Promise<void>;
  remove: (path: string) => void;
  clear: () => void;
  retry: (path: string) => Promise<void>;
  start: () => Promise<void>;
  cancel: () => Promise<void>;
  /** Exports the given finished files; resolves to the written paths, or null if the folder dialog was closed. */
  exportFiles: (paths: string[]) => Promise<string[] | null>;
}

const isBusy = (status: BatchStatus) => status !== "idle";

export const useFileTranscriptionStore = create<FileTranscriptionStore>(
  (set, get) => {
    const patchItem = (path: string, patch: Partial<FileItem>) =>
      set({ items: get().items.map((item) => (item.path === path ? { ...item, ...patch } : item)) });

    /** Runs one file; returns false when the batch should stop. */
    const runItem = async (path: string, options: FileJobOptions): Promise<boolean> => {
      patchItem(path, { status: "running", progress: null, error: null, startedAt: Date.now(), finishedAt: null });
      try {
        const result = await transcribeFile({ ...options, path });
        patchItem(path, { status: "done", result, finishedAt: Date.now() });
        return true;
      } catch (err: unknown) {
        const wasCancel = errorCode(err) === CANCELLED_CODE;
        patchItem(path, {
          status: wasCancel ? "cancelled" : "error",
          error: wasCancel ? null : formatTauriError(err),
          finishedAt: Date.now(),
        });
        return !wasCancel;
      }
    };

    const attachProgressListener = (): Promise<UnlistenFn> =>
      onEvent<FileTranscriptionProgressEvent>(
        "file_transcription_progress",
        (progress) => {
          const running = get().items.find((item) => item.status === "running");
          if (running) patchItem(running.path, { progress });
        },
      );

    const executePaths = async (paths: string[], options: FileJobOptions) => {
      set({ status: "running", cancelled: false });
      let unlisten: UnlistenFn | null = null;
      let stoppedByCancel = false;
      try {
        unlisten = await attachProgressListener();
        for (const path of paths) {
          // Checked before each file: the backend clears its cancel flag
          // when a new job begins, so a cancel between files must stop here.
          if (get().status === "cancelling" || !(await runItem(path, options))) {
            stoppedByCancel = true;
            break;
          }
        }
      } catch (err: unknown) {
        toast(formatTauriError(err), "error");
      } finally {
        unlisten?.();
        set({
          status: "idle",
          cancelled: stoppedByCancel || get().status === "cancelling",
        });
        void useHistoryStore.getState().load();
      }
    };

    return {
      items: [],
      options: null,
      picking: false,
      status: "idle",
      cancelled: false,
      exportFormat: "txt",
      exportIncludeTimestamps: false,
      exporting: false,

      initOptions: (defaults) => {
        if (!get().options) set({ options: normalizeOptions(defaults) });
      },

      setOptions: (patch) => {
        const { options, status } = get();
        if (!options || isBusy(status)) return;
        set({ options: normalizeOptionsPatch(options, patch) });
      },

      setExportFormat: (exportFormat) => set({ exportFormat }),

      setExportIncludeTimestamps: (exportIncludeTimestamps) =>
        set({ exportIncludeTimestamps }),

      pick: async () => {
        const { picking, status } = get();
        if (picking || isBusy(status)) return;
        set({ picking: true });
        try {
          const paths = await pickAudioFiles();
          if (paths.length > 0) {
            const { nextItems, addedCount } = mergeIncomingPaths(
              get().items,
              paths,
            );
            if (addedCount > 0) {
              set({ items: nextItems, cancelled: false });
            }
          }
        } finally {
          set({ picking: false });
        }
      },

      addDroppedPaths: async (paths) => {
        if (isBusy(get().status) || paths.length === 0) return;
        try {
          const registered = await registerDroppedAudioFiles(paths);
          if (registered.length === 0) return;
          const { nextItems, addedCount } = mergeIncomingPaths(
            get().items,
            registered,
          );
          if (addedCount > 0) {
            set({ items: nextItems, cancelled: false });
          }
        } catch (err: unknown) {
          toast(formatTauriError(err), "error");
        }
      },

      remove: (path) => {
        if (isBusy(get().status)) return;
        set({ items: get().items.filter((item) => item.path !== path) });
        void removeQueuedAudioFile(path).catch(() => {});
      },

      clear: () => {
        if (isBusy(get().status)) return;
        set({ items: [], cancelled: false });
        void clearQueuedAudioFiles().catch(() => {});
      },

      retry: async (path) => {
        const { options, status, picking } = get();
        if (!options || picking || isBusy(status)) return;
        await executePaths([path], options);
      },

      start: async () => {
        const { options, status, picking, items } = get();
        const pending = items
          .filter((item) => item.status !== "done")
          .map((item) => item.path);
        if (!options || picking || isBusy(status) || pending.length === 0) return;
        await executePaths(pending, options);
      },

      cancel: async () => {
        if (get().status !== "running") return;
        set({ status: "cancelling" });
        await cancelFileTranscription();
      },

      exportFiles: async (paths) => {
        const {
          exporting,
          exportFormat,
          exportIncludeTimestamps,
          options,
          items,
        } = get();
        const ready = items.filter((item) => paths.includes(item.path) && item.result);
        if (exporting || ready.length === 0) return null;
        set({ exporting: true });
        try {
          const directory = await pickExportDirectory();
          if (!directory) return null;
          return await exportTranscripts(
            directory,
            exportFormat,
            ready.map((item) => ({
              source_path: item.path,
              text: item.result?.text ?? "",
              segments: item.result?.segments ?? null,
              duration_ms: item.result?.duration_ms ?? null,
              language: options?.language ?? null,
              include_timestamps: exportIncludeTimestamps,
            })),
          );
        } finally {
          set({ exporting: false });
        }
      },
    };
  },
);
