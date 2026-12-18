import { createElement } from "react";
import { act, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import source from "./floating.tsx?raw";
import { setLanguage } from "./lib/i18n";
import * as tauri from "./lib/tauri";
import { FloatingApp } from "./floating";
import { useAppStore } from "./stores/appStore";
import { useSettingsStore } from "./stores/settingsStore";

/**
 * The overlay window is created hidden and revealed by the backend's
 * page-load hook. Revealing from the page must not wait on
 * requestAnimationFrame: WebKit suspends it while the window is hidden, so
 * the widget never appears on macOS or Linux.
 */
describe("floating entry point", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    delete document.documentElement.dataset.theme;
    setLanguage("en");
    useSettingsStore.setState({ settings: { language: "en" } });
    useAppStore.setState({
      state: "idle",
      durationSec: 0,
      wordCount: null,
      errorMessage: null,
      outcome: null,
    });
  });

  afterEach(() => {
    delete document.documentElement.dataset.theme;
    setLanguage("en");
    useSettingsStore.setState({ settings: { language: "en" } });
  });

  it("never gates the reveal on requestAnimationFrame", () => {
    expect(source).not.toMatch(/requestAnimationFrame\s*\(/);
  });

  it("loads initial theme from getSettings and syncs theme_changed events", async () => {
    let themeHandler: ((payload: unknown) => void) | undefined;
    vi.mocked(tauri.getSettings).mockResolvedValueOnce({ theme: "light" });
    vi.mocked(tauri.onEvent).mockImplementation((event, handler) => {
      if (event === "theme_changed") {
        themeHandler = handler as (payload: unknown) => void;
      }
      return Promise.resolve(() => undefined);
    });

    render(createElement(FloatingApp));

    await waitFor(() => {
      expect(document.documentElement.dataset.theme).toBe("light");
    });

    act(() => {
      themeHandler?.({ theme: "dark" });
    });

    expect(document.documentElement.dataset.theme).toBe("dark");
  });

  it("hydrates initial language from getSettings and renders localized widget copy", async () => {
    useAppStore.setState({ state: "processing" });
    vi.mocked(tauri.getSettings).mockResolvedValueOnce({ language: "id" });

    render(createElement(FloatingApp));

    await waitFor(() => {
      expect(useSettingsStore.getState().settings.language).toBe("id");
    });
    expect(screen.getByText("Memformat...")).toBeInTheDocument();
  });

  it("updates localized widget text live on language_changed events and cleans up on unmount", async () => {
    let languageHandler: ((payload: unknown) => void) | undefined;
    const unlistenLanguage = vi.fn();
    useAppStore.setState({ state: "processing" });
    vi.mocked(tauri.getSettings).mockResolvedValueOnce({ language: "en" });
    vi.mocked(tauri.onEvent).mockImplementation((event, handler) => {
      if (event === "language_changed") {
        languageHandler = handler as (payload: unknown) => void;
        return Promise.resolve(unlistenLanguage);
      }
      return Promise.resolve(() => undefined);
    });

    const { unmount } = render(createElement(FloatingApp));

    await waitFor(() => {
      expect(screen.getByText("Formatting...")).toBeInTheDocument();
    });

    act(() => {
      languageHandler?.({ language: "id" });
    });

    expect(useSettingsStore.getState().settings.language).toBe("id");
    expect(screen.getByText("Memformat...")).toBeInTheDocument();

    unmount();
    await waitFor(() => {
      expect(unlistenLanguage).toHaveBeenCalledTimes(1);
    });
  });

  it("ignores stale getSettings language when a language_changed event arrived first", async () => {
    let resolveSettings!: (value: Record<string, unknown>) => void;
    let languageHandler: ((payload: unknown) => void) | undefined;
    useAppStore.setState({ state: "processing" });

    vi.mocked(tauri.getSettings).mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveSettings = resolve;
        }),
    );
    vi.mocked(tauri.onEvent).mockImplementation((event, handler) => {
      if (event === "language_changed") {
        languageHandler = handler as (payload: unknown) => void;
      }
      return Promise.resolve(() => undefined);
    });

    render(createElement(FloatingApp));

    act(() => {
      languageHandler?.({ language: "id" });
    });
    expect(screen.getByText("Memformat...")).toBeInTheDocument();

    await act(async () => {
      resolveSettings({ language: "en" });
    });

    expect(useSettingsStore.getState().settings.language).toBe("id");
    expect(screen.getByText("Memformat...")).toBeInTheDocument();
  });
});
