import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { PerAppTab } from "./PerAppTab";
import * as tauri from "../../lib/tauri";
import { useCustomModesStore } from "../../stores/customModesStore";
import { useSettingsStore } from "../../stores/settingsStore";

describe("PerAppTab", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useCustomModesStore.getState().reset();
    vi.mocked(tauri.getCustomModes).mockResolvedValue([]);
    vi.mocked(tauri.getPerAppModes).mockResolvedValue([
      {
        id: 1,
        app_process_name: "slack.exe",
        app_display_name: "Slack",
        mode_id: "message",
      },
    ]);
    vi.mocked(tauri.listRunningApps).mockResolvedValue(["chrome.exe", "code.exe"]);
    vi.mocked(tauri.getActiveApp).mockResolvedValue("obsidian");
    useSettingsStore.setState({
      settings: { language: "en", per_app_mode: true },
      loaded: true,
      error: null,
    });
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("runs a 3s countdown on Detect (3s) before capturing active app and loads running app suggestions", async () => {
    vi.useFakeTimers();
    render(<PerAppTab />);

    await act(async () => {});
    expect(tauri.listRunningApps).toHaveBeenCalled();

    const detectBtn = screen.getByRole("button", { name: "Detect (3s)" });
    fireEvent.click(detectBtn);

    expect(tauri.getActiveApp).not.toHaveBeenCalled();
    expect(screen.getByText(/in 3s/)).toBeInTheDocument();

    await act(async () => {
      vi.advanceTimersByTime(2000);
    });
    expect(tauri.getActiveApp).not.toHaveBeenCalled();

    await act(async () => {
      vi.advanceTimersByTime(1000);
    });
    expect(tauri.getActiveApp).toHaveBeenCalledTimes(1);
    expect(screen.getByDisplayValue("obsidian")).toBeInTheDocument();
  });

  it("updates an existing rule mode inline via setPerAppMode without raw invoke", async () => {
    render(<PerAppTab />);

    const modeSelect = await screen.findByRole("combobox", {
      name: "Mode for slack.exe",
    });
    fireEvent.change(modeSelect, { target: { value: "email" } });

    await waitFor(() => {
      expect(tauri.setPerAppMode).toHaveBeenCalledWith({
        id: 1,
        app_process_name: "slack.exe",
        app_display_name: "Slack",
        mode_id: "email",
      });
    });
  });

  it("exposes saved custom modes in Add Rule and per-row selects and persists custom:<id>", async () => {
    const customModes = [
      {
        id: "mode-abc",
        name: "Meeting Notes",
        prompt: "Format into meeting notes",
        icon: "file-text",
        default_language: null,
        sort_order: 0,
        created_at: "2026-01-01T00:00:00Z",
        updated_at: "2026-01-01T00:00:00Z",
      },
    ];
    vi.mocked(tauri.getCustomModes).mockResolvedValue(customModes);

    render(<PerAppTab />);

    const addSelect = await screen.findByRole("combobox", { name: "Mode to apply" });
    await waitFor(() => {
      expect(screen.getAllByRole("option", { name: "Meeting Notes" })).toHaveLength(2);
    });

    const procInput = screen.getByLabelText("Process name (e.g. code, chrome, slack)");
    fireEvent.change(procInput, { target: { value: "notion.exe" } });
    fireEvent.change(addSelect, { target: { value: "custom:mode-abc" } });
    fireEvent.click(screen.getByRole("button", { name: "Add Rule" }));

    await waitFor(() => {
      expect(tauri.setPerAppMode).toHaveBeenCalledWith({
        id: 0,
        app_process_name: "notion.exe",
        app_display_name: "notion.exe",
        mode_id: "custom:mode-abc",
      });
    });

    const rowSelect = screen.getByRole("combobox", { name: "Mode for slack.exe" });
    fireEvent.change(rowSelect, { target: { value: "custom:mode-abc" } });

    await waitFor(() => {
      expect(tauri.setPerAppMode).toHaveBeenCalledWith({
        id: 1,
        app_process_name: "slack.exe",
        app_display_name: "Slack",
        mode_id: "custom:mode-abc",
      });
    });
  });

  it("preserves a safe fallback option when an existing rule references a missing custom mode", async () => {
    vi.mocked(tauri.getPerAppModes).mockResolvedValue([
      {
        id: 2,
        app_process_name: "zoom.exe",
        app_display_name: "Zoom",
        mode_id: "custom:removed-id",
      },
    ]);

    render(<PerAppTab />);

    const rowSelect = await screen.findByRole("combobox", {
      name: "Mode for zoom.exe",
    });
    expect(rowSelect).toHaveValue("custom:removed-id");
    expect(screen.getByRole("option", { name: "Custom" })).toBeInTheDocument();
  });
});
