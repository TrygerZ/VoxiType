import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { GeneralTab } from "./GeneralTab";
import * as tauri from "../../lib/tauri";
import { useSettingsStore } from "../../stores/settingsStore";

describe("GeneralTab data directory settings", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(tauri.getDataDirectory).mockReset().mockResolvedValue({
      active: "/default/app/data",
      default: "/default/app/data",
      pending: null,
      lastError: null,
    });
    vi.mocked(tauri.pickDataDirectory).mockReset().mockResolvedValue(null);
    vi.mocked(tauri.setDataDirectory).mockReset().mockResolvedValue(undefined);
    vi.mocked(tauri.restrictDataDirectory).mockReset().mockResolvedValue(undefined);
    vi.mocked(tauri.restartApp).mockReset().mockResolvedValue(undefined);
    useSettingsStore.setState({
      settings: {
        language: "id",
        floating_widget: true,
      },
      loaded: true,
      error: null,
    });
  });

  it("renders normal state with active directory and no pending or last_error", async () => {
    vi.mocked(tauri.getDataDirectory).mockResolvedValueOnce({
      active: "/active/data/dir",
      default: "/default/data/dir",
      pending: null,
      lastError: null,
    });

    render(<GeneralTab />);

    await waitFor(() => {
      expect(screen.getByTestId("active-data-directory")).toHaveTextContent(
        "/active/data/dir",
      );
    });
    expect(screen.queryByTestId("pending-data-directory")).not.toBeInTheDocument();
    expect(screen.queryByTestId("restart-app-button")).not.toBeInTheDocument();
    expect(
      screen.queryByTestId("data-directory-last-error"),
    ).not.toBeInTheDocument();
    expect(screen.getByTestId("offline-migration-note")).toHaveTextContent(
      "Model dan runtime offline yang sudah diunduh disalin ke folder baru saat restart.",
    );
  });

  it("renders pending state when directory is awaiting restart", async () => {
    vi.mocked(tauri.getDataDirectory).mockResolvedValueOnce({
      active: "/active/data/dir",
      default: "/default/data/dir",
      pending: "/pending/restart/dir",
      lastError: null,
    });

    render(<GeneralTab />);

    await waitFor(() => {
      expect(screen.getByTestId("active-data-directory")).toHaveTextContent(
        "/active/data/dir",
      );
    });
    const pendingElement = await screen.findByTestId("pending-data-directory");
    expect(pendingElement).toBeInTheDocument();
    expect(pendingElement).toHaveTextContent("/pending/restart/dir");
    expect(screen.getByTestId("restart-app-button")).toBeInTheDocument();
    expect(
      screen.queryByTestId("data-directory-last-error"),
    ).not.toBeInTheDocument();
    expect(screen.getByTestId("offline-migration-note")).toHaveTextContent(
      "Model dan runtime offline yang sudah diunduh disalin ke folder baru saat restart.",
    );
  });

  it("renders last_error when previous directory migration failed", async () => {
    vi.mocked(tauri.getDataDirectory).mockResolvedValueOnce({
      active: "/default/data/dir",
      default: "/default/data/dir",
      pending: null,
      lastError: "Target directory not writable",
    });

    render(<GeneralTab />);

    await waitFor(() => {
      expect(screen.getByTestId("active-data-directory")).toHaveTextContent(
        "/default/data/dir",
      );
    });
    const errorElement = await screen.findByTestId("data-directory-last-error");
    expect(errorElement).toBeInTheDocument();
    expect(errorElement).toHaveTextContent("Target directory not writable");
  });

  it("successful Apply sets pending and does not overwrite active location", async () => {
    const user = userEvent.setup();
    vi.mocked(tauri.getDataDirectory).mockResolvedValueOnce({
      active: "/active/data/dir",
      default: "/default/data/dir",
      pending: null,
      lastError: null,
    });
    vi.mocked(tauri.pickDataDirectory).mockResolvedValueOnce("/new/chosen/dir");
    vi.mocked(tauri.setDataDirectory).mockResolvedValueOnce(undefined);

    render(<GeneralTab />);

    await waitFor(() => {
      expect(screen.getByTestId("active-data-directory")).toHaveTextContent(
        "/active/data/dir",
      );
    });
    const applyButton = screen.getByRole("button", { name: "Terapkan" });
    expect(applyButton).toBeDisabled();

    // Click Choose folder
    const chooseButton = screen.getByRole("button", { name: /Pilih folder/i });
    await user.click(chooseButton);

    // Selected path is shown and Apply button is enabled
    expect(
      await screen.findByTestId("selected-data-directory"),
    ).toHaveTextContent("/new/chosen/dir");
    expect(applyButton).toBeEnabled();

    // Click Apply
    await user.click(applyButton);

    await waitFor(() => {
      expect(tauri.setDataDirectory).toHaveBeenCalledWith("/new/chosen/dir");
    });

    // Assert active location label is STILL unchanged
    expect(screen.getByTestId("active-data-directory")).toHaveTextContent(
      "/active/data/dir",
    );

    // Assert pending restart element is shown with the new path
    const pendingElement = await screen.findByTestId("pending-data-directory");
    expect(pendingElement).toHaveTextContent("/new/chosen/dir");
    expect(screen.getByTestId("restart-app-button")).toBeInTheDocument();

    // Assert success status is displayed
    expect(screen.getByTestId("data-directory-status")).toBeInTheDocument();
    // Selected preview is cleared
    expect(screen.queryByTestId("selected-data-directory")).not.toBeInTheDocument();
  });

  it("offers to restrict permissions when another account can write the folder", async () => {
    const user = userEvent.setup();
    vi.mocked(tauri.getDataDirectory).mockResolvedValueOnce({
      active: "/active/data/dir",
      default: "/default/data/dir",
      pending: null,
      lastError: null,
    });
    vi.mocked(tauri.pickDataDirectory).mockResolvedValueOnce("D:\\VoxiType");
    vi.mocked(tauri.setDataDirectory).mockRejectedValueOnce({
      code: "DataDirectoryAcl",
      message: "grants write or control access to 'Authenticated Users'",
    });
    vi.mocked(tauri.restrictDataDirectory).mockResolvedValueOnce(undefined);

    render(<GeneralTab />);

    await waitFor(() => {
      expect(screen.getByTestId("active-data-directory")).toHaveTextContent(
        "/active/data/dir",
      );
    });
    await user.click(screen.getByRole("button", { name: /Pilih folder/i }));
    await screen.findByTestId("selected-data-directory");
    await user.click(screen.getByRole("button", { name: "Terapkan" }));

    expect(await screen.findByTestId("acl-restrict-prompt")).toBeInTheDocument();

    await user.click(screen.getByTestId("acl-restrict-confirm"));

    await waitFor(() => {
      expect(tauri.restrictDataDirectory).toHaveBeenCalledWith("D:\\VoxiType");
    });
    expect(await screen.findByTestId("restart-app-button")).toBeInTheDocument();
  });

  it("renders loading state while data directory is fetching", () => {
    vi.mocked(tauri.getDataDirectory).mockReturnValueOnce(new Promise(() => {}));

    render(<GeneralTab />);

    expect(screen.getByTestId("active-data-directory")).toHaveTextContent(
      "Memuat lokasi...",
    );
  });

  it("announces status and error with proper accessibility roles", async () => {
    const user = userEvent.setup();
    vi.mocked(tauri.getDataDirectory).mockResolvedValueOnce({
      active: "/default/data/dir",
      default: "/default/data/dir",
      pending: null,
      lastError: "Previous migration failed",
    });
    vi.mocked(tauri.pickDataDirectory).mockResolvedValueOnce("/new/path");
    vi.mocked(tauri.setDataDirectory).mockResolvedValueOnce(undefined);

    render(<GeneralTab />);

    const lastErrorEl = await screen.findByTestId("data-directory-last-error");
    expect(lastErrorEl).toHaveAttribute("role", "alert");

    const chooseButton = screen.getByRole("button", { name: /Pilih folder/i });
    await user.click(chooseButton);
    await screen.findByTestId("selected-data-directory");
    const applyButton = screen.getByRole("button", { name: "Terapkan" });
    await user.click(applyButton);

    const statusEl = await screen.findByTestId("data-directory-status");
    expect(statusEl).toHaveAttribute("role", "status");
  });

  it("disables choose and apply buttons while operation is in-flight", async () => {
    let resolvePick: ((path: string) => void) | undefined;
    vi.mocked(tauri.getDataDirectory).mockResolvedValueOnce({
      active: "/active/data/dir",
      default: "/default/data/dir",
      pending: null,
      lastError: null,
    });
    vi.mocked(tauri.pickDataDirectory).mockReturnValueOnce(
      new Promise((resolve) => {
        resolvePick = resolve;
      }),
    );

    const user = userEvent.setup();
    render(<GeneralTab />);

    await screen.findByTestId("active-data-directory");
    const chooseButton = screen.getByRole("button", { name: /Pilih folder/i });
    const applyButton = screen.getByRole("button", { name: "Terapkan" });

    expect(chooseButton).toBeEnabled();
    expect(applyButton).toBeDisabled();

    const clickPromise = user.click(chooseButton);
    await waitFor(() => {
      expect(chooseButton).toBeDisabled();
    });

    resolvePick!("/resolved/path");
    await clickPromise;

    await waitFor(() => {
      expect(chooseButton).toBeEnabled();
      expect(applyButton).toBeEnabled();
    });
  });

  it("clicking restart button calls restartApp", async () => {
    const user = userEvent.setup();
    vi.mocked(tauri.getDataDirectory).mockResolvedValueOnce({
      active: "/active/data/dir",
      default: "/default/data/dir",
      pending: "/pending/restart/dir",
      lastError: null,
    });
    vi.mocked(tauri.restartApp).mockResolvedValueOnce(undefined);

    render(<GeneralTab />);

    const restartBtn = await screen.findByTestId("restart-app-button");
    expect(restartBtn).toBeInTheDocument();
    await user.click(restartBtn);

    expect(tauri.restartApp).toHaveBeenCalledWith(false);
  });

  it("asks for confirmation when restart is refused with WorkInProgress", async () => {
    const user = userEvent.setup();
    vi.mocked(tauri.getDataDirectory).mockResolvedValueOnce({
      active: "/active/data/dir",
      default: "/default/data/dir",
      pending: "/pending/restart/dir",
      lastError: null,
    });
    vi.mocked(tauri.restartApp)
      .mockRejectedValueOnce({ code: "WorkInProgress", message: "busy" })
      .mockResolvedValueOnce(undefined);

    render(<GeneralTab />);

    const restartBtn = await screen.findByTestId("restart-app-button");
    await user.click(restartBtn);

    // Inline two-step confirmation appears instead of restarting.
    expect(
      await screen.findByTestId("restart-app-confirm-button"),
    ).toBeInTheDocument();
    expect(tauri.restartApp).toHaveBeenCalledWith(false);

    await user.click(screen.getByTestId("restart-app-confirm-button"));
    await waitFor(() => {
      expect(tauri.restartApp).toHaveBeenCalledWith(true);
    });
  });

  it("cancelling the restart confirmation does not restart", async () => {
    const user = userEvent.setup();
    vi.mocked(tauri.getDataDirectory).mockResolvedValueOnce({
      active: "/active/data/dir",
      default: "/default/data/dir",
      pending: "/pending/restart/dir",
      lastError: null,
    });
    vi.mocked(tauri.restartApp).mockRejectedValueOnce({
      code: "WorkInProgress",
      message: "busy",
    });

    render(<GeneralTab />);

    await user.click(await screen.findByTestId("restart-app-button"));
    await screen.findByTestId("restart-app-confirm-button");
    await user.click(screen.getByTestId("restart-app-cancel-button"));

    expect(screen.queryByTestId("restart-app-confirm-button")).not.toBeInTheDocument();
    expect(screen.getByTestId("restart-app-button")).toBeInTheDocument();
    expect(tauri.restartApp).toHaveBeenCalledTimes(1);
  });
});

describe("GeneralTab accessible names", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useSettingsStore.setState({
      settings: { language: "id", floating_widget: true },
      loaded: true,
      error: null,
    });
  });

  it("exposes accessible names on each settings control", () => {
    render(<GeneralTab />);

    expect(
      screen.getByRole("combobox", { name: "Bahasa antarmuka" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("switch", { name: "Widget melayang" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("switch", { name: "Mulai saat login" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("switch", { name: "Pembaruan otomatis" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("switch", { name: "Statistik penggunaan anonim" }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("switch", { name: "Suara perekaman" }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("switch", { name: "Mode perintah" }),
    ).not.toBeInTheDocument();
  });
});

describe("GeneralTab auto-hide floating widget settings", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useSettingsStore.setState({
      settings: {
        language: "id",
        floating_widget: true,
        floating_widget_auto_hide_seconds: 0,
      },
      loaded: true,
      error: null,
    });
  });

  it("renders toggle switch and number input with initial disabled state when off", () => {
    render(<GeneralTab />);

    const toggle = screen.getByTestId("widget-auto-hide-switch");
    const input = screen.getByTestId("widget-auto-hide-input");

    expect(toggle).toBeInTheDocument();
    expect(toggle).toHaveAttribute("aria-checked", "false");
    expect(input).toBeInTheDocument();
    expect(input).toBeDisabled();
    expect(input).toHaveValue(3);
  });

  it("toggling auto-hide ON persists minimum default (3 seconds)", async () => {
    const user = userEvent.setup();
    render(<GeneralTab />);

    const toggle = screen.getByTestId("widget-auto-hide-switch");
    await user.click(toggle);

    await waitFor(() => {
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "floating_widget_auto_hide_seconds",
        3,
      );
    });
  });

  it("toggling auto-hide OFF persists 0 (disabled)", async () => {
    useSettingsStore.setState({
      settings: {
        language: "id",
        floating_widget: true,
        floating_widget_auto_hide_seconds: 10,
      },
      loaded: true,
      error: null,
    });

    const user = userEvent.setup();
    render(<GeneralTab />);

    const toggle = screen.getByTestId("widget-auto-hide-switch");
    expect(toggle).toHaveAttribute("aria-checked", "true");
    const input = screen.getByTestId("widget-auto-hide-input");
    expect(input).toBeEnabled();
    expect(input).toHaveValue(10);

    await user.click(toggle);

    await waitFor(() => {
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "floating_widget_auto_hide_seconds",
        0,
      );
    });
  });

  it("valid number change within 3-60 persists new value", async () => {
    useSettingsStore.setState({
      settings: {
        language: "id",
        floating_widget: true,
        floating_widget_auto_hide_seconds: 5,
      },
      loaded: true,
      error: null,
    });

    const user = userEvent.setup();
    render(<GeneralTab />);

    const input = screen.getByTestId("widget-auto-hide-input");
    await user.clear(input);
    await user.type(input, "15");

    await waitFor(() => {
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "floating_widget_auto_hide_seconds",
        15,
      );
    });
  });

  it("invalid number changes outside 3-60 are rejected/ignored by UI", async () => {
    useSettingsStore.setState({
      settings: {
        language: "id",
        floating_widget: true,
        floating_widget_auto_hide_seconds: 5,
      },
      loaded: true,
      error: null,
    });

    const user = userEvent.setup();
    render(<GeneralTab />);

    const input = screen.getByTestId("widget-auto-hide-input");
    vi.mocked(tauri.updateSetting).mockClear();

    // Value below minimum (2 < 3)
    await user.clear(input);
    await user.type(input, "2");
    expect(tauri.updateSetting).not.toHaveBeenCalled();

    // Value above maximum (100 > 60)
    fireEvent.change(input, { target: { value: "100" } });
    expect(tauri.updateSetting).not.toHaveBeenCalled();

    // Negative value (-1 < 3)
    fireEvent.change(input, { target: { value: "-1" } });
    expect(tauri.updateSetting).not.toHaveBeenCalled();
  });

  it("disables auto-hide controls when floating widget is disabled", () => {
    useSettingsStore.setState({
      settings: {
        language: "id",
        floating_widget: false,
        floating_widget_auto_hide_seconds: 5,
      },
      loaded: true,
      error: null,
    });

    render(<GeneralTab />);

    const toggle = screen.getByTestId("widget-auto-hide-switch");
    const input = screen.getByTestId("widget-auto-hide-input");

    expect(toggle).toBeDisabled();
    expect(input).toBeDisabled();
  });
});

describe("GeneralTab theme and retention settings", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useSettingsStore.setState({
      settings: {
        language: "en",
        theme: "dark",
        history_retention_days: 90,
      },
      loaded: true,
      error: null,
    });
  });

  it("switches Theme preference via Dark / Light / System control and persists history retention", async () => {
    const user = userEvent.setup();
    render(<GeneralTab />);

    const lightBtn = screen.getByRole("button", { name: "Light" });
    await user.click(lightBtn);
    await waitFor(() => {
      expect(tauri.updateSetting).toHaveBeenCalledWith("theme", "light");
    });

    const retentionSelect = screen.getByRole("combobox", {
      name: "History retention",
    });
    expect(retentionSelect).toHaveValue("90");
    await user.selectOptions(retentionSelect, "30");
    await waitFor(() => {
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "history_retention_days",
        30,
      );
    });
  });
});
