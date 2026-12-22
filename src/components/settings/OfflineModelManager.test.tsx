import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { OfflineModelManager } from "./OfflineModelManager";
import * as tauri from "../../lib/tauri";
import { resetPlatformCache } from "../../lib/usePlatform";
import { useOfflineStore } from "../../stores/offlineStore";
import { useSettingsStore } from "../../stores/settingsStore";
import type { OfflineCatalogStatus } from "../../types/app";
import type { OfflineDownloadProgressEvent } from "../../types/events";

const BASE_MODELS: OfflineCatalogStatus["models"] = [
  {
    id: "tiny",
    name: "Tiny",
    filename: "ggml-tiny.bin",
    size_bytes: 77_691_713,
    ram_mb: 273,
    quantization: "F16",
    recommended: false,
    installed: false,
    partial_bytes: 0,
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
    installed: false,
    partial_bytes: 0,
    active: false,
  },
  {
    id: "small",
    name: "Small",
    filename: "ggml-small.bin",
    size_bytes: 487_601_967,
    ram_mb: 852,
    quantization: "F16",
    recommended: false,
    installed: false,
    partial_bytes: 0,
    active: false,
  },
  {
    id: "medium-q5_0",
    name: "Medium Q5_0",
    filename: "ggml-medium-q5_0.bin",
    size_bytes: 539_212_467,
    ram_mb: 1_200,
    quantization: "Q5_0",
    recommended: false,
    installed: false,
    partial_bytes: 0,
    active: false,
  },
  {
    id: "large-v3-turbo-q5_0",
    name: "Large v3 Turbo Q5_0",
    filename: "ggml-large-v3-turbo-q5_0.bin",
    size_bytes: 574_041_195,
    ram_mb: 1_100,
    quantization: "Q5_0",
    recommended: false,
    installed: false,
    partial_bytes: 0,
    active: false,
  },
  {
    id: "large-v3-turbo-q8_0",
    name: "Large v3 Turbo Q8_0",
    filename: "ggml-large-v3-turbo-q8_0.bin",
    size_bytes: 874_188_075,
    ram_mb: 1_600,
    quantization: "Q8_0",
    recommended: false,
    installed: false,
    partial_bytes: 0,
    active: false,
  },
];

const FRESH_WINDOWS_CATALOG: OfflineCatalogStatus = {
  mode: "managed_server",
  server_running: false,
  server_port: null,
  active_runtime_id: null,
  active_model_id: null,
  runtimes: [
    {
      id: "whisper-server-win-x64-cpu",
      name: "whisper-server (CPU)",
      platform: "windows-x86_64",
      accelerator: "cpu",
      version: "b5907",
      size_bytes: 9_168_428,
      installed: false,
      partial_bytes: 0,
      active: false,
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
  models: BASE_MODELS,
};

const WARM_CATALOG: OfflineCatalogStatus = {
  ...FRESH_WINDOWS_CATALOG,
  server_running: true,
  server_port: 54120,
  active_runtime_id: "whisper-server-win-x64-cpu",
  active_model_id: "base",
  runtimes: FRESH_WINDOWS_CATALOG.runtimes.map((r) =>
    r.id === "whisper-server-win-x64-cpu"
      ? { ...r, installed: true, active: true }
      : r,
  ),
  models: BASE_MODELS.map((m) =>
    m.id === "base" ? { ...m, installed: true, active: true } : m,
  ),
};

describe("OfflineModelManager", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    resetPlatformCache();
    useOfflineStore.getState().reset();
    useSettingsStore.setState({
      settings: {
        language: "en",
        whisper_cpp_mode: "managed_server",
        whisper_server_idle_unload_minutes: 15,
      },
      loaded: true,
      error: null,
    });
    vi.mocked(tauri.getOfflineCatalog).mockResolvedValue(FRESH_WINDOWS_CATALOG);
    vi.mocked(tauri.getSettings).mockResolvedValue({
      language: "en",
      whisper_cpp_mode: "managed_server",
      whisper_server_idle_unload_minutes: 15,
    });
    vi.mocked(tauri.onEvent).mockResolvedValue(vi.fn());
  });

  it("renders 3 fixed-height skeletons while loading initial catalog", () => {
    vi.mocked(tauri.getOfflineCatalog).mockReturnValue(new Promise(() => {}));
    vi.mocked(tauri.onEvent).mockReturnValue(new Promise(() => {}));
    const { container } = render(<OfflineModelManager platform="windows" />);

    const busyRegion = container.querySelector('[aria-busy="true"]');
    expect(busyRegion).toBeInTheDocument();
    expect(busyRegion?.querySelectorAll(".h-\\[84px\\]")).toHaveLength(3);
  });

  it("renders load error alert and retries loading catalog", async () => {
    const user = userEvent.setup();
    vi.mocked(tauri.getOfflineCatalog)
      .mockRejectedValueOnce({ code: "StorageError", message: "disk busy" })
      .mockResolvedValueOnce(FRESH_WINDOWS_CATALOG);

    render(<OfflineModelManager platform="windows" />);

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent(/Failed to load offline catalog/i);
    expect(alert).toHaveTextContent(/disk busy/i);

    await user.click(screen.getByRole("button", { name: "Retry" }));
    await screen.findByRole("button", { name: "Install Runtime" });
    expect(tauri.getOfflineCatalog).toHaveBeenCalledTimes(2);
  });

  it("renders fresh offline state with runtime install CTA and all 6 models", async () => {
    render(<OfflineModelManager platform="windows" />);

    expect(
      await screen.findByRole("button", { name: "Install Runtime" }),
    ).toBeInTheDocument();
    expect(screen.getAllByText("Not installed").length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText("Tiny")).toBeInTheDocument();
    expect(screen.getByText("Base")).toBeInTheDocument();
    expect(screen.getByText("Small")).toBeInTheDocument();
    expect(screen.getByText("Medium Q5_0")).toBeInTheDocument();
    expect(screen.getByText("Large v3 Turbo Q5_0")).toBeInTheDocument();
    expect(screen.getByText("Large v3 Turbo Q8_0")).toBeInTheDocument();
    expect(screen.getByText("Recommended")).toBeInTheDocument();
    expect(screen.getAllByText("Best Accuracy")).toHaveLength(2);
  });

  it("shows warm server status, stops server, and updates idle auto-unload setting", async () => {
    const user = userEvent.setup();
    vi.mocked(tauri.getOfflineCatalog).mockResolvedValue(WARM_CATALOG);
    const onReadyChange = vi.fn();

    render(
      <OfflineModelManager platform="windows" onReadyChange={onReadyChange} />,
    );

    await screen.findByText("Warm");
    expect(screen.getByText(/127\.0\.0\.1:54120/)).toBeInTheDocument();
    expect(onReadyChange).toHaveBeenLastCalledWith(true);

    const idleSelect = screen.getByRole("combobox", {
      name: "Idle auto-unload",
    });
    await user.selectOptions(idleSelect, "30");
    expect(tauri.updateSetting).toHaveBeenCalledWith(
      "whisper_server_idle_unload_minutes",
      30,
    );

    vi.mocked(tauri.getOfflineCatalog).mockResolvedValueOnce({
      ...WARM_CATALOG,
      server_running: false,
      server_port: null,
    });
    await user.click(screen.getByRole("button", { name: "Stop Server" }));
    expect(tauri.stopWhisperServer).toHaveBeenCalledTimes(1);
    await waitFor(() => {
      expect(screen.getByText("Stopped")).toBeInTheDocument();
    });
  });

  it("filters accelerator rail per OS and shows unavailable guidance on Vulkan and macOS", async () => {
    const user = userEvent.setup();
    const { unmount } = render(<OfflineModelManager platform="windows" />);

    await screen.findByRole("radio", { name: "CPU" });
    expect(screen.getByRole("radio", { name: "CUDA" })).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: "Vulkan" })).toBeInTheDocument();
    expect(
      screen.queryByRole("radio", { name: "Metal" }),
    ).not.toBeInTheDocument();

    await user.click(screen.getByRole("radio", { name: "Vulkan" }));
    expect(
      screen.getByText(/managed runtime is not available/i),
    ).toBeInTheDocument();
    expect(screen.queryByText(/Homebrew/i)).not.toBeInTheDocument();
    unmount();

    useOfflineStore.getState().reset();
    vi.mocked(tauri.getOfflineCatalog).mockResolvedValue({
      ...FRESH_WINDOWS_CATALOG,
      runtimes: [],
    });
    const macRender = render(<OfflineModelManager platform="macos" />);
    expect(
      await screen.findByRole("radio", { name: "Metal" }),
    ).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: "CPU" })).toBeInTheDocument();
    expect(
      screen.queryByRole("radio", { name: "CUDA" }),
    ).not.toBeInTheDocument();
    expect(await screen.findByText(/Homebrew/i)).toBeInTheDocument();
    macRender.unmount();

    useOfflineStore.getState().reset();
    render(<OfflineModelManager platform="linux" />);
    expect(
      await screen.findByRole("radio", { name: "Vulkan" }),
    ).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: "CPU" })).toBeInTheDocument();
    expect(
      screen.queryByRole("radio", { name: "Metal" }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("radio", { name: "CUDA" }),
    ).not.toBeInTheDocument();
  });

  it("displays downloading, verifying, and extracting progress, locks sibling buttons, and cancels", async () => {
    const user = userEvent.setup();
    let listener: ((payload: OfflineDownloadProgressEvent) => void) | undefined;
    vi.mocked(tauri.onEvent).mockImplementation(async (_name, handler) => {
      listener = handler as (payload: OfflineDownloadProgressEvent) => void;
      return () => {};
    });

    render(<OfflineModelManager platform="windows" />);
    await screen.findByRole("button", { name: "Install Runtime" });

    act(() => {
      listener?.({
        item_id: "small",
        kind: "model",
        downloaded_bytes: 200_000_000,
        total_bytes: 487_601_967,
        speed_bps: 12_500_000,
        status: "downloading",
      });
    });

    expect(screen.getByText(/41%/)).toBeInTheDocument();
    expect(screen.getByText(/MB\/s/)).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Install Runtime" }),
    ).toBeDisabled();
    for (const btn of screen.getAllByRole("button", { name: "Download" })) {
      expect(btn).toBeDisabled();
    }

    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(tauri.cancelOfflineDownload).toHaveBeenCalledTimes(1);
    expect(
      screen.getByRole("button", { name: "Cancelling..." }),
    ).toBeDisabled();

    act(() => {
      listener?.({
        item_id: "small",
        kind: "model",
        downloaded_bytes: 487_601_967,
        total_bytes: 487_601_967,
        speed_bps: 0,
        status: "verifying",
      });
    });
    expect(
      screen.getByText("Verifying SHA-256 checksum..."),
    ).toBeInTheDocument();

    act(() => {
      listener?.({
        item_id: "small",
        kind: "model",
        downloaded_bytes: 487_601_967,
        total_bytes: 487_601_967,
        speed_bps: 0,
        status: "extracting",
      });
    });
    expect(screen.getByText("Extracting runtime...")).toBeInTheDocument();
  });

  it("supports partial Resume and Discard actions", async () => {
    const user = userEvent.setup();
    vi.mocked(tauri.getOfflineCatalog).mockResolvedValue({
      ...FRESH_WINDOWS_CATALOG,
      models: BASE_MODELS.map((m) =>
        m.id === "tiny" ? { ...m, partial_bytes: 38_845_856 } : m,
      ),
    });

    render(<OfflineModelManager platform="windows" />);
    const resumeBtn = await screen.findByRole("button", {
      name: /Resume \(50%\)/,
    });
    const discardBtn = screen.getByRole("button", { name: "Discard" });

    await user.click(discardBtn);
    expect(tauri.deleteOfflineItem).toHaveBeenCalledWith("model", "tiny");

    vi.mocked(tauri.downloadOfflineItem).mockResolvedValueOnce(undefined);
    await user.click(resumeBtn);
    expect(tauri.downloadOfflineItem).toHaveBeenCalledWith("model", "tiny");
  });

  it("maps DiskSpaceLow and ChecksumMismatch action errors inline", async () => {
    const user = userEvent.setup();
    render(<OfflineModelManager platform="windows" />);
    await screen.findByText("Tiny");

    act(() => {
      useOfflineStore.setState({
        actionError: {
          itemId: "tiny",
          kind: "model",
          code: "DiskSpaceLow",
          message: "low disk",
        },
      });
    });
    expect(screen.getByRole("alert")).toHaveTextContent(/Not enough disk space/i);

    act(() => {
      useOfflineStore.setState({
        actionError: {
          itemId: "tiny",
          kind: "model",
          code: "ChecksumMismatch",
          message: "bad sha",
        },
      });
    });
    expect(screen.getByRole("alert")).toHaveTextContent(
      /Checksum verification failed/i,
    );

    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("requires 2-step confirmation before deleting an installed model", async () => {
    const user = userEvent.setup();
    vi.mocked(tauri.getOfflineCatalog).mockResolvedValue(WARM_CATALOG);
    render(<OfflineModelManager platform="windows" />);

    const deleteBtn = await screen.findByRole("button", {
      name: "Delete Base",
    });
    await user.click(deleteBtn);
    expect(tauri.deleteOfflineItem).not.toHaveBeenCalled();

    expect(screen.getByText(/Free 141 MB/i)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Confirm Delete" }));
    expect(tauri.deleteOfflineItem).toHaveBeenCalledWith("model", "base");
  });

  it("renders compact onboarding mode with 3 starter models and notifies onReadyChange", async () => {
    const onReadyChange = vi.fn();
    render(
      <OfflineModelManager
        compact
        platform="windows"
        onReadyChange={onReadyChange}
      />,
    );

    await screen.findByText("Tiny");
    expect(screen.getByText("Base")).toBeInTheDocument();
    expect(screen.getByText("Large v3 Turbo Q5_0")).toBeInTheDocument();
    expect(screen.queryByText("Small")).not.toBeInTheDocument();
    expect(screen.queryByText("Medium Q5_0")).not.toBeInTheDocument();
    expect(screen.queryByText("Large v3 Turbo Q8_0")).not.toBeInTheDocument();
    expect(
      screen.getByText(/View all offline models anytime/i),
    ).toBeInTheDocument();
    expect(onReadyChange).toHaveBeenLastCalledWith(false);
  });

  it("keeps BYO details collapsed by default, toggles whisper_cpp_mode, and renders byoChildren", async () => {
    const user = userEvent.setup();
    const { container } = render(
      <OfflineModelManager
        platform="windows"
        byoChildren={<div>Custom BYO Controls</div>}
      />,
    );

    await screen.findByText("Tiny");
    const details = container.querySelector("details");
    expect(details).toBeInTheDocument();
    expect(details).not.toHaveAttribute("open");

    await user.click(
      screen.getByText("Advanced: Bring Your Own whisper-cli"),
    );
    expect(details).toHaveAttribute("open");
    expect(screen.getByText("Custom BYO Controls")).toBeInTheDocument();

    const byoSwitch = screen.getByRole("switch", {
      name: /Use manual whisper-cli instead of managed server/i,
    });
    expect(byoSwitch).toHaveAttribute("aria-checked", "false");
    await user.click(byoSwitch);

    expect(tauri.updateSetting).toHaveBeenCalledWith(
      "whisper_cpp_mode",
      "byo_cli",
    );
  });

  it("updates labels reactively when settings.language switches from en to id", async () => {
    render(<OfflineModelManager platform="windows" />);
    expect(
      await screen.findByRole("button", { name: "Install Runtime" }),
    ).toBeInTheDocument();
    expect(screen.getByText("Speech Models (GGML Catalog)")).toBeInTheDocument();

    act(() => {
      useSettingsStore.setState((state) => ({
        settings: { ...state.settings, language: "id" },
      }));
    });

    expect(
      screen.getByRole("button", { name: "Pasang Runtime" }),
    ).toBeInTheDocument();
    expect(screen.getByText("Model Ucapan (Katalog GGML)")).toBeInTheDocument();
  });
});
