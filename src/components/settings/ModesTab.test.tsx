import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { ModesTab } from "./ModesTab";
import * as tauri from "../../lib/tauri";
import { useCustomModesStore } from "../../stores/customModesStore";
import { useSettingsStore } from "../../stores/settingsStore";
import type { CustomMode } from "../../types/app";

const SAMPLE_MODE: CustomMode = {
  id: "cm-1",
  name: "Meeting Notes",
  prompt: "Extract decisions and action items.",
  icon: "file-text",
  default_language: "en",
  sort_order: 0,
  created_at: "2026-01-01T00:00:00Z",
  updated_at: "2026-01-01T00:00:00Z",
};

describe("ModesTab", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useCustomModesStore.getState().reset();
    useCustomModesStore.setState({ loaded: true, loading: false, error: null });
    useSettingsStore.setState({
      settings: {
        language: "en",
        active_mode: "dictation",
        command_mode: false,
        translation_enabled: false,
        translation_target: "en",
      },
      loaded: true,
      error: null,
    });
  });

  it("controls active mode, command mode, and post-transcription translation", async () => {
    const user = userEvent.setup();
    render(<ModesTab />);

    const commandSwitch = screen.getByRole("switch", { name: "Command mode" });
    await user.click(commandSwitch);
    expect(tauri.updateSetting).toHaveBeenCalledWith("command_mode", true);

    const translateSwitch = screen.getByRole("switch", {
      name: "Translate after transcription",
    });
    await user.click(translateSwitch);
    expect(tauri.updateSetting).toHaveBeenCalledWith(
      "translation_enabled",
      true,
    );
  });

  it("omits file from active mode options and coerces legacy file mode to dictation", () => {
    useSettingsStore.setState({
      settings: {
        language: "en",
        active_mode: "file",
      },
      loaded: true,
      error: null,
    });

    render(<ModesTab />);

    const modeSelect = screen.getByRole("combobox", { name: "Active mode" });
    expect(modeSelect).toHaveValue("dictation");
    expect(
      screen.queryByRole("option", { name: /File/i }),
    ).not.toBeInTheDocument();
    expect(
      screen.getAllByRole("option", { name: /Dictation|Message|Email/i }),
    ).toHaveLength(3);
  });

  it("uses 30-language LanguageSelect for translation target without Auto or Universal", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        active_mode: "dictation",
        translation_enabled: true,
        translation_target: "en",
      },
      loaded: true,
      error: null,
    });

    render(<ModesTab />);

    const targetTrigger = screen.getByRole("combobox", {
      name: "Target language",
    });
    expect(targetTrigger).toBeEnabled();
    await user.click(targetTrigger);

    const listbox = screen.getByRole("listbox");
    const options = within(listbox).getAllByRole("option");
    expect(options).toHaveLength(30);
    expect(
      within(listbox).queryByRole("option", { name: /Auto-detect/i }),
    ).not.toBeInTheDocument();
    expect(
      within(listbox).queryByRole("option", { name: /Universal/i }),
    ).not.toBeInTheDocument();

    const searchInput = screen.getByRole("textbox", {
      name: /Search language/i,
    });
    await user.type(searchInput, "Japanese");
    await user.keyboard("{Enter}");

    expect(tauri.updateSetting).toHaveBeenCalledWith(
      "translation_target",
      "ja",
    );
  });

  it("disables translation target LanguageSelect when translation is off", () => {
    render(<ModesTab />);

    const targetTrigger = screen.getByRole("combobox", {
      name: "Target language",
    });
    expect(targetTrigger).toBeDisabled();
  });

  it("includes saved custom modes in Active Mode select and still omits file", () => {
    useCustomModesStore.setState({
      modes: [SAMPLE_MODE],
      loaded: true,
      loading: false,
      error: null,
    });

    render(<ModesTab />);

    const modeSelect = screen.getByRole("combobox", { name: "Active mode" });
    expect(
      within(modeSelect).getByRole("option", { name: "Meeting Notes" }),
    ).toHaveValue("custom:cm-1");
    expect(
      within(modeSelect).queryByRole("option", { name: /^File$/i }),
    ).not.toBeInTheDocument();
  });

  it("renders empty state when no custom modes exist", () => {
    render(<ModesTab />);

    expect(screen.getByText("No custom modes yet")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "From Template" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "New Mode" }),
    ).toBeInTheDocument();
  });

  it("opens prefilled editor from template without auto-saving (AC-5.1)", async () => {
    const user = userEvent.setup();
    render(<ModesTab />);

    await user.click(screen.getByRole("button", { name: "From Template" }));
    const menu = screen.getByRole("menu");
    expect(within(menu).getAllByRole("menuitem")).toHaveLength(5);

    await user.click(within(menu).getByRole("menuitem", { name: /Meeting Notes/i }));

    expect(tauri.createCustomMode).not.toHaveBeenCalled();
    const dialog = screen.getByRole("dialog", { name: "Create Custom Mode" });
    expect(within(dialog).getByLabelText("Name")).toHaveValue("Meeting Notes");
    expect(
      within(dialog).getByLabelText("Formatting instructions (Prompt)"),
    ).not.toHaveValue("");
  });

  it("sets active_mode to custom:<id> when clicking Use", async () => {
    const user = userEvent.setup();
    useCustomModesStore.setState({
      modes: [SAMPLE_MODE],
      loaded: true,
      loading: false,
      error: null,
    });

    render(<ModesTab />);

    await user.click(screen.getByRole("button", { name: "Use" }));
    expect(tauri.updateSetting).toHaveBeenCalledWith(
      "active_mode",
      "custom:cm-1",
    );
  });

  it("requires 2-step confirmation before deleting a custom mode (AC-5.3)", async () => {
    const user = userEvent.setup();
    vi.mocked(tauri.deleteCustomMode).mockResolvedValueOnce(undefined);
    useCustomModesStore.setState({
      modes: [SAMPLE_MODE],
      loaded: true,
      loading: false,
      error: null,
    });

    render(<ModesTab />);

    await user.click(screen.getByRole("button", { name: "Delete" }));
    expect(tauri.deleteCustomMode).not.toHaveBeenCalled();
    expect(
      screen.getByText("If active or used in app rules, it will reset to Dictation."),
    ).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Confirm Delete" }));
    expect(tauri.deleteCustomMode).toHaveBeenCalledWith("cm-1");
  });
});
