import { create } from "zustand";

import {
  activateOfflineItem,
  cancelOfflineDownload,
  deleteOfflineItem,
  downloadOfflineItem,
  errorCode,
  formatTauriError,
  getOfflineCatalog,
  onEvent,
  stopWhisperServer,
} from "../lib/tauri";
import type { OfflineCatalogStatus, OfflineItemKind } from "../types/app";
import type {
  OfflineDownloadProgressEvent,
  OfflineDownloadStatus,
} from "../types/events";
import { useSettingsStore } from "./settingsStore";

export interface ActiveOfflineDownload {
  itemId: string;
  kind: OfflineItemKind;
  downloadedBytes: number;
  totalBytes: number;
  speedBps: number;
  status: OfflineDownloadStatus;
  error?: string;
}

export interface OfflineActionError {
  itemId: string;
  kind: OfflineItemKind;
  code?: string;
  message: string;
}

export interface OfflineStore {
  catalog: OfflineCatalogStatus | null;
  loading: boolean;
  loaded: boolean;
  error: string | null;
  activeDownload: ActiveOfflineDownload | null;
  cancelling: boolean;
  busyItemKey: string | null;
  actionError: OfflineActionError | null;
  loadCatalog: () => Promise<void>;
  subscribeProgress: () => Promise<() => void>;
  downloadItem: (kind: OfflineItemKind, id: string) => Promise<void>;
  cancelDownload: () => Promise<void>;
  deleteItem: (kind: OfflineItemKind, id: string) => Promise<void>;
  activateItem: (kind: OfflineItemKind, id: string) => Promise<void>;
  stopServer: () => Promise<void>;
  clearActionError: () => void;
  reset: () => void;
}

const ACTIVE_DOWNLOAD_STATUSES = new Set<OfflineDownloadStatus>([
  "downloading",
  "verifying",
  "extracting",
]);

function isActiveDownloadStatus(status: OfflineDownloadStatus): boolean {
  return ACTIVE_DOWNLOAD_STATUSES.has(status);
}

function makeItemKey(kind: OfflineItemKind, id: string): string {
  return `${kind}:${id}`;
}

function lookupCatalogSizes(
  catalog: OfflineCatalogStatus | null,
  kind: OfflineItemKind,
  id: string,
): { partialBytes: number; totalBytes: number } {
  if (!catalog) {
    return { partialBytes: 0, totalBytes: 0 };
  }
  const entry =
    kind === "runtime"
      ? catalog.runtimes.find((r) => r.id === id)
      : catalog.models.find((m) => m.id === id);
  return {
    partialBytes: entry?.partial_bytes ?? 0,
    totalBytes: entry?.size_bytes ?? 0,
  };
}

const INITIAL_STATE = {
  catalog: null as OfflineCatalogStatus | null,
  loading: false,
  loaded: false,
  error: null as string | null,
  activeDownload: null as ActiveOfflineDownload | null,
  cancelling: false,
  busyItemKey: null as string | null,
  actionError: null as OfflineActionError | null,
};

export const useOfflineStore = create<OfflineStore>((set, get) => {
  let requestSeq = 0;

  const loadCatalog = async () => {
    const seq = ++requestSeq;
    set({ loading: true });
    try {
      const catalog = await getOfflineCatalog();
      if (seq === requestSeq) {
        set({ catalog, loading: false, loaded: true, error: null });
      }
    } catch (err: unknown) {
      if (seq === requestSeq) {
        set({ loaded: true, loading: false, error: formatTauriError(err) });
      }
    }
  };

  const handleProgressEvent = (event: OfflineDownloadProgressEvent) => {
    if (isActiveDownloadStatus(event.status)) {
      set({
        activeDownload: {
          itemId: event.item_id,
          kind: event.kind,
          downloadedBytes: event.downloaded_bytes,
          totalBytes: event.total_bytes,
          speedBps: event.speed_bps,
          status: event.status,
          error: event.error,
        },
      });
      return;
    }

    if (event.status === "done" || event.status === "cancelled") {
      set({ activeDownload: null, cancelling: false });
      void loadCatalog();
      return;
    }

    const existing = get().actionError;
    const hasRicherError =
      existing !== null &&
      existing.itemId === event.item_id &&
      existing.kind === event.kind &&
      existing.code !== undefined;

    set({
      activeDownload: null,
      cancelling: false,
      ...(event.error && !hasRicherError
        ? {
            actionError: {
              itemId: event.item_id,
              kind: event.kind,
              message: event.error,
            },
          }
        : {}),
    });
    void loadCatalog();
  };

  return {
    ...INITIAL_STATE,
    loadCatalog,

    subscribeProgress: async () => {
      let disposed = false;
      let unlisten: (() => void) | null = null;
      const cleanup = () => {
        if (disposed) return;
        disposed = true;
        if (unlisten) {
          unlisten();
          unlisten = null;
        }
      };

      const stop = await onEvent<OfflineDownloadProgressEvent>(
        "offline_download_progress",
        (event) => {
          if (disposed) return;
          handleProgressEvent(event);
        },
      );

      if (disposed) {
        stop();
        return cleanup;
      }

      unlisten = stop;
      return cleanup;
    },

    downloadItem: async (kind, id) => {
      const current = get().activeDownload;
      if (current && isActiveDownloadStatus(current.status)) {
        throw new Error("Another offline download is already in progress");
      }

      const { partialBytes, totalBytes } = lookupCatalogSizes(
        get().catalog,
        kind,
        id,
      );

      set({
        activeDownload: {
          itemId: id,
          kind,
          downloadedBytes: partialBytes,
          totalBytes,
          speedBps: 0,
          status: "downloading",
        },
        cancelling: false,
        actionError: null,
      });

      try {
        await downloadOfflineItem(kind, id);
        set({ activeDownload: null, cancelling: false });
        await Promise.all([loadCatalog(), useSettingsStore.getState().load()]);
      } catch (err: unknown) {
        const code = errorCode(err);
        set({ activeDownload: null, cancelling: false });
        if (code === "Cancelled") {
          await loadCatalog();
          return;
        }
        set({
          actionError: {
            itemId: id,
            kind,
            code,
            message: formatTauriError(err),
          },
        });
        await loadCatalog();
        throw err;
      }
    },

    cancelDownload: async () => {
      set({ cancelling: true });
      try {
        await cancelOfflineDownload();
      } catch (err: unknown) {
        set({ cancelling: false });
        throw err;
      }
    },

    deleteItem: async (kind, id) => {
      const key = makeItemKey(kind, id);
      set({ busyItemKey: key });
      try {
        await deleteOfflineItem(kind, id);
        await Promise.all([loadCatalog(), useSettingsStore.getState().load()]);
      } finally {
        set((state) => (state.busyItemKey === key ? { busyItemKey: null } : state));
      }
    },

    activateItem: async (kind, id) => {
      const key = makeItemKey(kind, id);
      set({ busyItemKey: key });
      try {
        await activateOfflineItem(kind, id);
        await Promise.all([loadCatalog(), useSettingsStore.getState().load()]);
      } finally {
        set((state) => (state.busyItemKey === key ? { busyItemKey: null } : state));
      }
    },

    stopServer: async () => {
      await stopWhisperServer();
      await loadCatalog();
    },

    clearActionError: () => {
      set({ actionError: null });
    },

    reset: () => {
      requestSeq += 1;
      set({ ...INITIAL_STATE });
    },
  };
});
