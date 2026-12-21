import { beforeEach, describe, expect, it, vi } from "vitest";

import {
  createCustomMode,
  deleteCustomMode,
  getCustomModes,
  getSettings,
  updateCustomMode,
} from "../lib/tauri";
import {
  CUSTOM_MODE_ICONS,
  MODE_TEMPLATES,
  formatCustomModeId,
  parseCustomModeId,
} from "../lib/modeTemplates";
import { useCustomModesStore } from "./customModesStore";
import { useSettingsStore } from "./settingsStore";
import type { CustomMode } from "../types/app";

const MODE_A: CustomMode = {
  id: "mode-a",
  name: "Meeting Notes",
  prompt: "Extract decisions and action items.",
  icon: "file-text",
  default_language: "en",
  sort_order: 0,
  created_at: "2026-12-21T00:00:00Z",
  updated_at: "2026-12-21T00:00:00Z",
};

const MODE_B: CustomMode = {
  id: "mode-b",
  name: "Coding Prompt",
  prompt: "Rewrite as a concise engineering prompt.",
  icon: "code",
  default_language: null,
  sort_order: 1,
  created_at: "2026-12-21T00:01:00Z",
  updated_at: "2026-12-21T00:01:00Z",
};

describe("modeTemplates helpers", () => {
  it("formats and parses custom:<id> mode identifiers", () => {
    expect(formatCustomModeId("abc-123")).toBe("custom:abc-123");
    expect(parseCustomModeId("custom:abc-123")).toBe("abc-123");
    expect(parseCustomModeId("custom:")).toBeNull();
    expect(parseCustomModeId("dictation")).toBeNull();
  });

  it("exposes exactly 5 curated starter templates using valid curated icons", () => {
    expect(MODE_TEMPLATES).toHaveLength(5);
    const icons = new Set<string>(CUSTOM_MODE_ICONS);
    for (const tpl of MODE_TEMPLATES) {
      expect(icons.has(tpl.icon)).toBe(true);
      expect(tpl.prompt.trim().length).toBeGreaterThan(10);
      expect(tpl.sampleText.trim().length).toBeGreaterThan(5);
    }
  });
});

describe("useCustomModesStore", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useCustomModesStore.setState({
      modes: [],
      loading: false,
      loaded: false,
      error: null,
    });
  });

  it("loads custom modes from backend and tracks loaded state", async () => {
    vi.mocked(getCustomModes).mockResolvedValueOnce([MODE_A, MODE_B]);

    await useCustomModesStore.getState().load();

    const state = useCustomModesStore.getState();
    expect(state.modes).toEqual([MODE_A, MODE_B]);
    expect(state.loading).toBe(false);
    expect(state.loaded).toBe(true);
    expect(state.error).toBeNull();
  });

  it("creates, updates, and deletes modes while refreshing settings on delete", async () => {
    vi.mocked(createCustomMode).mockResolvedValueOnce(MODE_A);
    const created = await useCustomModesStore.getState().create({
      name: MODE_A.name,
      prompt: MODE_A.prompt,
      icon: MODE_A.icon,
      default_language: MODE_A.default_language,
    });
    expect(created).toEqual(MODE_A);
    expect(useCustomModesStore.getState().modes).toEqual([MODE_A]);

    const updatedMode: CustomMode = { ...MODE_A, name: "Exec Summary" };
    vi.mocked(updateCustomMode).mockResolvedValueOnce(updatedMode);
    const updated = await useCustomModesStore.getState().update(MODE_A.id, {
      name: "Exec Summary",
      prompt: MODE_A.prompt,
      icon: MODE_A.icon,
      default_language: MODE_A.default_language,
    });
    expect(updated.name).toBe("Exec Summary");
    expect(useCustomModesStore.getState().modes[0].name).toBe("Exec Summary");

    useSettingsStore.setState({
      settings: { active_mode: "custom:mode-a" },
      loaded: true,
    });
    vi.mocked(deleteCustomMode).mockResolvedValueOnce(undefined);
    vi.mocked(getSettings).mockResolvedValueOnce({ active_mode: "dictation" });

    await useCustomModesStore.getState().remove(MODE_A.id);

    expect(deleteCustomMode).toHaveBeenCalledWith(MODE_A.id);
    expect(useCustomModesStore.getState().modes).toEqual([]);
    expect(useSettingsStore.getState().settings.active_mode).toBe("dictation");
  });

  it("keeps list-level error scoped to load failures without overwriting it on mutation errors", async () => {
    vi.mocked(createCustomMode).mockRejectedValueOnce(new Error("duplicate name"));

    await expect(
      useCustomModesStore.getState().create({
        name: MODE_A.name,
        prompt: MODE_A.prompt,
        icon: MODE_A.icon,
        default_language: null,
      }),
    ).rejects.toThrow("duplicate name");

    expect(useCustomModesStore.getState().error).toBeNull();
  });
});
