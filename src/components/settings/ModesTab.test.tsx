import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { ModesTab } from "./ModesTab";
import * as tauri from "../../lib/tauri";
import { useSettingsStore } from "../../stores/settingsStore";

describe("ModesTab", () => {
  beforeEach(() => {
    vi.clearAllMocks();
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
});
