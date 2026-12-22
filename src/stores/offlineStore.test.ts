import { beforeEach, describe, expect, it, vi } from "vitest";

import { en, id } from "../lib/i18n";
import {
  activateOfflineItem,
  cancelOfflineDownload,
  deleteOfflineItem,
  downloadOfflineItem,
  getOfflineCatalog,
  getSettings,
  onEvent,
  stopWhisperServer,
} from "../lib/tauri";
import type { OfflineCatalogStatus } from "../types/app";
import type { OfflineDownloadProgressEvent } from "../types/events";
import { useOfflineStore } from "./offlineStore";
import { useSettingsStore } from "./settingsStore";

const SAMPLE_CATALOG: OfflineCatalogStatus = {
  mode: "managed_server",
  server_running: true,
  server_port: 54120,
  active_runtime_id: "whisper-server-win-x64-cpu",
  active_model_id: "base",
  runtimes: [
    {
      id: "whisper-server-win-x64-cpu",
      name: "whisper-server (CPU)",
      platform: "windows-x86_64",
      accelerator: "cpu",
      version: "b5907",
      size_bytes: 9_168_428,
      installed: true,
      partial_bytes: 0,
      active: true,
      available_for_platform: true,
    },
    {
      id: "whisper-server-win-x64-cuda",
      name: "whisper-server (CUDA 12.4)",
      platform: "windows-x86_64",
      accelerator: "cuda",
      version: "b5907",
      size_bytes: 735_571_214,
      installed: false,
      partial_bytes: 0,
      active: false,
      available_for_platform: true,
    },
  ],
  models: [
    {
      id: "tiny",
      name: "Tiny",
      filename: "ggml-tiny.bin",
      size_bytes: 77_691_713,
      ram_mb: 273,
      quantization: "F16",
      recommended: false,
      installed: false,
      partial_bytes: 20_000_000,
      active: false,
    },
    {
      id: "base",
      name: "Base",
      filename: "ggml-base.bin",
      size_bytes: 147_951_465,
      ram_mb: 388,
      quantization: "F16",
      recommended: true,
      installed: true,
      partial_bytes: 0,
      active: true,
    },
  ],
};

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe("useOfflineStore", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useOfflineStore.setState({
      catalog: null,
      loading: false,
      loaded: false,
      error: null,
      activeDownload: null,
      cancelling: false,
      busyItemKey: null,
      actionError: null,
    });
    useSettingsStore.setState({ settings: {}, loaded: false, error: null });
  });

  it("loads catalog status and ignores stale out-of-order responses", async () => {
    const first = deferred<OfflineCatalogStatus>();
    const second = deferred<OfflineCatalogStatus>();
    vi.mocked(getOfflineCatalog)
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(second.promise);

    const p1 = useOfflineStore.getState().loadCatalog();
    const p2 = useOfflineStore.getState().loadCatalog();

    const newerCatalog: OfflineCatalogStatus = {
      ...SAMPLE_CATALOG,
      server_port: 55555,
    };
    second.resolve(newerCatalog);
    await p2;

    first.resolve(SAMPLE_CATALOG);
    await p1;

    const state = useOfflineStore.getState();
    expect(state.loaded).toBe(true);
    expect(state.loading).toBe(false);
    expect(state.error).toBeNull();
    expect(state.catalog?.server_port).toBe(55555);
  });

  it("records load error without crashing when getOfflineCatalog rejects", async () => {
    vi.mocked(getOfflineCatalog).mockRejectedValueOnce({
      code: "StorageError",
      message: "database locked",
    });

    await useOfflineStore.getState().loadCatalog();

    const state = useOfflineStore.getState();
    expect(state.loaded).toBe(true);
    expect(state.loading).toBe(false);
    expect(state.error).toContain("database locked");
  });

  it("tracks active download, enforces single-download lock, and refreshes catalog and settings on completion", async () => {
    useOfflineStore.setState({ catalog: SAMPLE_CATALOG, loaded: true });
    const pending = deferred<void>();
    vi.mocked(downloadOfflineItem).mockReturnValueOnce(pending.promise);
    vi.mocked(getOfflineCatalog).mockResolvedValueOnce({
      ...SAMPLE_CATALOG,
      models: SAMPLE_CATALOG.models.map((m) =>
        m.id === "tiny" ? { ...m, installed: true, partial_bytes: 0 } : m,
      ),
    });
    vi.mocked(getSettings).mockResolvedValueOnce({
      whisper_cpp_mode: "managed_server",
      whisper_server_model_id: "tiny",
    });

    const firstDownload = useOfflineStore.getState().downloadItem("model", "tiny");

    expect(useOfflineStore.getState().activeDownload).toMatchObject({
      itemId: "tiny",
      kind: "model",
      downloadedBytes: 20_000_000,
      totalBytes: 77_691_713,
      status: "downloading",
    });

    await expect(
      useOfflineStore.getState().downloadItem("runtime", "whisper-server-win-x64-cuda"),
    ).rejects.toThrow();
    expect(downloadOfflineItem).toHaveBeenCalledTimes(1);

    pending.resolve(undefined);
    await firstDownload;

    const state = useOfflineStore.getState();
    expect(downloadOfflineItem).toHaveBeenCalledWith("model", "tiny");
    expect(state.activeDownload).toBeNull();
    expect(state.actionError).toBeNull();
    expect(state.catalog?.models.find((m) => m.id === "tiny")?.installed).toBe(true);
    expect(useSettingsStore.getState().settings.whisper_cpp_mode).toBe("managed_server");
  });

  it("handles Cancelled download without setting actionError while refreshing partial progress", async () => {
    useOfflineStore.setState({ catalog: SAMPLE_CATALOG, loaded: true });
    vi.mocked(downloadOfflineItem).mockRejectedValueOnce({
      code: "Cancelled",
      message: "Download cancelled",
    });
    vi.mocked(getOfflineCatalog).mockResolvedValueOnce({
      ...SAMPLE_CATALOG,
      models: SAMPLE_CATALOG.models.map((m) =>
        m.id === "tiny" ? { ...m, partial_bytes: 35_000_000 } : m,
      ),
    });

    await useOfflineStore.getState().downloadItem("model", "tiny");

    const state = useOfflineStore.getState();
    expect(state.activeDownload).toBeNull();
    expect(state.cancelling).toBe(false);
    expect(state.actionError).toBeNull();
    expect(state.catalog?.models.find((m) => m.id === "tiny")?.partial_bytes).toBe(
      35_000_000,
    );
  });

  it("captures DiskSpaceLow and ChecksumMismatch codes in actionError and refreshes catalog", async () => {
    useOfflineStore.setState({ catalog: SAMPLE_CATALOG, loaded: true });
    vi.mocked(downloadOfflineItem).mockRejectedValueOnce({
      code: "DiskSpaceLow",
      message: "Need at least 700 MB free",
    });
    vi.mocked(getOfflineCatalog).mockResolvedValueOnce(SAMPLE_CATALOG);

    await expect(
      useOfflineStore.getState().downloadItem("model", "tiny"),
    ).rejects.toEqual({
      code: "DiskSpaceLow",
      message: "Need at least 700 MB free",
    });

    expect(useOfflineStore.getState().activeDownload).toBeNull();
    expect(useOfflineStore.getState().actionError).toEqual({
      itemId: "tiny",
      kind: "model",
      code: "DiskSpaceLow",
      message: "Need at least 700 MB free",
    });

    useOfflineStore.getState().clearActionError();
    expect(useOfflineStore.getState().actionError).toBeNull();
  });

  it("subscribes to offline_download_progress events across downloading, verifying, extracting, and done", async () => {
    let listener: ((payload: OfflineDownloadProgressEvent) => void) | undefined;
    const unlisten = vi.fn();
    vi.mocked(onEvent).mockImplementationOnce(async (_name, handler) => {
      listener = handler as (payload: OfflineDownloadProgressEvent) => void;
      return unlisten;
    });
    vi.mocked(getOfflineCatalog).mockResolvedValue(SAMPLE_CATALOG);

    const stop = await useOfflineStore.getState().subscribeProgress();
    expect(onEvent).toHaveBeenCalledWith(
      "offline_download_progress",
      expect.any(Function),
    );

    listener?.({
      item_id: "whisper-server-win-x64-cpu",
      kind: "runtime",
      downloaded_bytes: 4_000_000,
      total_bytes: 9_168_428,
      speed_bps: 1_500_000,
      status: "downloading",
    });
    expect(useOfflineStore.getState().activeDownload).toEqual({
      itemId: "whisper-server-win-x64-cpu",
      kind: "runtime",
      downloadedBytes: 4_000_000,
      totalBytes: 9_168_428,
      speedBps: 1_500_000,
      status: "downloading",
      error: undefined,
    });

    listener?.({
      item_id: "whisper-server-win-x64-cpu",
      kind: "runtime",
      downloaded_bytes: 9_168_428,
      total_bytes: 9_168_428,
      speed_bps: 0,
      status: "verifying",
    });
    expect(useOfflineStore.getState().activeDownload?.status).toBe("verifying");

    listener?.({
      item_id: "whisper-server-win-x64-cpu",
      kind: "runtime",
      downloaded_bytes: 9_168_428,
      total_bytes: 9_168_428,
      speed_bps: 0,
      status: "extracting",
    });
    expect(useOfflineStore.getState().activeDownload?.status).toBe("extracting");

    listener?.({
      item_id: "whisper-server-win-x64-cpu",
      kind: "runtime",
      downloaded_bytes: 9_168_428,
      total_bytes: 9_168_428,
      speed_bps: 0,
      status: "done",
    });
    expect(useOfflineStore.getState().activeDownload).toBeNull();
    expect(getOfflineCatalog).toHaveBeenCalled();

    stop();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it("cancels download, activates/deletes items, and stops server with catalog and settings sync", async () => {
    vi.mocked(getOfflineCatalog).mockResolvedValue({
      ...SAMPLE_CATALOG,
      server_running: false,
      server_port: null,
    });
    vi.mocked(getSettings).mockResolvedValue({
      whisper_cpp_mode: "managed_server",
    });

    await useOfflineStore.getState().cancelDownload();
    expect(cancelOfflineDownload).toHaveBeenCalledTimes(1);
    expect(useOfflineStore.getState().cancelling).toBe(true);

    await useOfflineStore.getState().activateItem("model", "base");
    expect(activateOfflineItem).toHaveBeenCalledWith("model", "base");
    expect(useOfflineStore.getState().busyItemKey).toBeNull();
    expect(getSettings).toHaveBeenCalled();

    await useOfflineStore.getState().deleteItem("model", "tiny");
    expect(deleteOfflineItem).toHaveBeenCalledWith("model", "tiny");
    expect(useOfflineStore.getState().busyItemKey).toBeNull();

    await useOfflineStore.getState().stopServer();
    expect(stopWhisperServer).toHaveBeenCalledTimes(1);
    expect(useOfflineStore.getState().catalog?.server_running).toBe(false);
  });
});

describe("v0.11.0 offline i18n contracts", () => {
  it("defines required v0.11.0 keys in both EN and ID with strict ASCII hyphens", () => {
    const requiredKeys = [
      "offline.runtime.status_warm",
      "offline.runtime.status_stopped",
      "offline.runtime.status_not_installed",
      "offline.runtime.idle_unload_label",
      "offline.runtime.idle_never",
      "offline.runtime.stop_server",
      "offline.runtime.section_title",
      "offline.runtime.accelerator_label",
      "offline.runtime.install_btn",
      "offline.runtime.unavailable_guidance",
      "offline.models.section_title",
      "offline.models.download_btn",
      "offline.models.resume_btn",
      "offline.models.cancel_btn",
      "offline.models.cancelling_btn",
      "offline.models.activate_btn",
      "offline.models.active_badge",
      "offline.models.recommended_badge",
      "offline.models.delete_btn",
      "offline.models.confirm_delete",
      "offline.progress.verifying",
      "offline.progress.extracting",
      "offline.error.disk_space_low",
      "offline.error.checksum_mismatch",
      "offline.byo.summary",
      "offline.byo.switch_label",
      "data_directory.offline_migration_note",
    ] as const;

    expect(Object.keys(en).sort()).toEqual(Object.keys(id).sort());

    for (const key of requiredKeys) {
      expect(en[key], `en[${key}] missing`).toBeTruthy();
      expect(id[key], `id[${key}] missing`).toBeTruthy();
      expect(en[key], `en[${key}] contains em/en dash`).not.toMatch(/[\u2013\u2014]/);
      expect(id[key], `id[${key}] contains em/en dash`).not.toMatch(/[\u2013\u2014]/);
    }

    expect(en["data_directory.offline_migration_note"].toLowerCase()).toContain("copied");
    expect(id["data_directory.offline_migration_note"].toLowerCase()).toContain("disalin");
  });
});
