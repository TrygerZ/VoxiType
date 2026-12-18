import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { DictionaryPanel } from "./DictionaryPanel";
import * as tauri from "../../lib/tauri";
import { useDictionaryStore } from "../../stores/dictionaryStore";
import { useSettingsStore } from "../../stores/settingsStore";
import type { DictionaryEntry } from "../../types/app";

const SAMPLE_ENTRIES: DictionaryEntry[] = [
  {
    id: "d1",
    word: "voxy type",
    pronunciation: null,
    category: "custom",
    replacement: "VoxiType",
    language: "en",
    usage_count: 48,
    is_active: true,
  },
  {
    id: "d2",
    word: "kubernetes",
    pronunciation: null,
    category: "custom",
    replacement: null,
    language: "all",
    usage_count: 12,
    is_active: true,
  },
  {
    id: "d3",
    word: "kalo misalkan",
    pronunciation: null,
    category: "custom",
    replacement: "kalau misalnya",
    language: "id",
    usage_count: 5,
    is_active: false,
  },
];

describe("DictionaryPanel", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(tauri.getDictionary).mockResolvedValue(SAMPLE_ENTRIES);
    useSettingsStore.setState({ settings: { language: "en", stt_language: "en" } });
    useDictionaryStore.setState({
      entries: SAMPLE_ENTRIES,
      loading: false,
      error: null,
    });
  });

  it("disables Add when word is blank and submits trimmed entry with language", async () => {
    const user = userEvent.setup();
    render(<DictionaryPanel />);

    const addBtn = screen.getByRole("button", { name: "+ Add" });
    expect(addBtn).toBeDisabled();

    await user.type(
      screen.getByPlaceholderText("Word or spoken phrase (e.g. voxy type)"),
      "tauri",
    );
    await user.type(
      screen.getByPlaceholderText("Replacement (optional, e.g. VoxiType)"),
      "Tauri",
    );
    expect(addBtn).toBeEnabled();

    await user.click(addBtn);

    await waitFor(() => {
      expect(tauri.addDictionaryWord).toHaveBeenCalledWith(
        expect.objectContaining({
          word: "tauri",
          replacement: "Tauri",
          language: "en",
          is_active: true,
        }),
      );
    });
  });

  it("defaults new entry language to Universal (all) when stt_language is auto and renders Universal badge", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: { language: "en", stt_language: "auto" },
    });

    render(<DictionaryPanel />);

    const langCombo = screen.getByRole("combobox", {
      name: "Dictionary language",
    });
    expect(langCombo).toHaveTextContent("Universal (All)");

    expect(screen.getByText("Universal")).toBeInTheDocument();
    expect(screen.getByText("EN")).toBeInTheDocument();
    expect(screen.getByText("ID")).toBeInTheDocument();

    await user.type(
      screen.getByPlaceholderText("Word or spoken phrase (e.g. voxy type)"),
      "PostgreSQL",
    );
    await user.click(screen.getByRole("button", { name: "+ Add" }));

    await waitFor(() => {
      expect(tauri.addDictionaryWord).toHaveBeenCalledWith(
        expect.objectContaining({
          word: "PostgreSQL",
          language: "all",
        }),
      );
    });
  });

  it("filters entries by search query and All / Active / Replacements chips", async () => {
    const user = userEvent.setup();
    render(<DictionaryPanel />);

    await screen.findByText("voxy type");

    await user.click(screen.getByRole("button", { name: "Active (2)" }));
    expect(screen.queryByText("kalo misalkan")).not.toBeInTheDocument();
    expect(screen.getByText("kubernetes")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Replacements (2)" }));
    expect(screen.queryByText("kubernetes")).not.toBeInTheDocument();
    expect(screen.getByText("voxy type")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "All (3)" }));
    await user.type(
      screen.getByPlaceholderText("Filter 3 dictionary entries..."),
      "kube",
    );
    expect(screen.getByText("kubernetes")).toBeInTheDocument();
    expect(screen.queryByText("voxy type")).not.toBeInTheDocument();
  });

  it("supports inline edit preserving entry id and updating language, active Switch toggle, and delete", async () => {
    const user = userEvent.setup();
    render(<DictionaryPanel />);
    await screen.findByText("voxy type");

    await user.click(screen.getByRole("button", { name: "Edit voxy type" }));
    const wordInput = screen.getByDisplayValue("voxy type");
    const repInput = screen.getByDisplayValue("VoxiType");
    expect(wordInput).toHaveAttribute("maxLength", "256");
    expect(repInput).toHaveAttribute("maxLength", "256");

    await user.clear(wordInput);
    await user.type(wordInput, "Voxy Type");
    await user.clear(repInput);
    await user.type(repInput, "VoxiType Pro");

    // Change inline-edit language to Universal (All)
    const langCombos = screen.getAllByRole("combobox", {
      name: "Dictionary language",
    });
    await user.click(langCombos[1]);
    await user.click(screen.getByRole("option", { name: /Universal \(All\)/i }));

    await user.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() => {
      expect(tauri.updateDictionaryWord).toHaveBeenCalledWith(
        expect.objectContaining({
          id: "d1",
          word: "Voxy Type",
          replacement: "VoxiType Pro",
          language: "all",
        }),
      );
    });
    expect(tauri.deleteDictionaryWord).not.toHaveBeenCalled();

    // Failed inline rename keeps edit row intact and never deletes the entry.
    vi.mocked(tauri.updateDictionaryWord).mockRejectedValueOnce(
      new Error("Dictionary word already exists for this language"),
    );
    await user.click(screen.getByRole("button", { name: "Edit voxy type" }));
    const retryWordInput = screen.getByDisplayValue("voxy type");
    await user.clear(retryWordInput);
    await user.type(retryWordInput, "kubernetes");
    await user.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => {
      expect(tauri.updateDictionaryWord).toHaveBeenCalledTimes(2);
    });
    expect(tauri.deleteDictionaryWord).not.toHaveBeenCalled();
    expect(screen.getByDisplayValue("kubernetes")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Cancel" }));

    await user.click(
      screen.getByRole("switch", { name: "Deactivate voxy type" }),
    );
    expect(tauri.setDictionaryActive).toHaveBeenCalledWith("d1", false);

    await user.click(screen.getByRole("button", { name: "Delete kubernetes" }));
    expect(tauri.deleteDictionaryWord).toHaveBeenCalledWith("d2");
  });

  it("mentions Universal Auto-mode boost in empty state", async () => {
    vi.mocked(tauri.getDictionary).mockResolvedValue([]);
    useDictionaryStore.setState({
      entries: [],
      loading: false,
      error: null,
    });

    render(<DictionaryPanel />);

    expect(
      await screen.findByText(
        "Universal words stay boosted even in Auto language mode.",
      ),
    ).toBeInTheDocument();
  });
});
