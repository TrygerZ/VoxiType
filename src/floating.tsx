import React, { useEffect } from "react";
import ReactDOM from "react-dom/client";
import { FloatingWidget } from "./components/floating-widget/FloatingWidget";
import { useTauriEvents } from "./hooks/useTauriEvents";
import { setLanguage } from "./lib/i18n";
import { getSettings, onEvent, revealFloatingWidget } from "./lib/tauri";
import { applyTheme, normalizeThemePreference } from "./lib/theme";
import { useSettingsStore } from "./stores/settingsStore";
import type { LanguageChangedEvent, ThemeChangedEvent } from "./types/events";
import "./styles/index.css";

// Make the overlay window background transparent.
document.documentElement.classList.add("vx-transparent");
document.body.classList.add("vx-transparent");

function applyOverlayLanguage(rawLanguage: unknown) {
  if (typeof rawLanguage !== "string" || !rawLanguage) return;
  setLanguage(rawLanguage);
  useSettingsStore.setState((s) => ({
    settings: { ...s.settings, language: rawLanguage },
  }));
}

export function FloatingApp() {
  // Tell the backend the page mounted so it can re-sync the pipeline state.
  // The window itself is revealed by the backend's page-load hook: WebKit
  // suspends requestAnimationFrame while the window is hidden, so a reveal
  // driven from here would never run on macOS or Linux.
  useEffect(() => {
    void revealFloatingWidget();
  }, []);

  // Load initial theme & language preferences and keep the overlay synced live.
  useEffect(() => {
    let active = true;
    let hasThemeEvent = false;
    let hasLanguageEvent = false;
    let cleanupTheme: () => void = () => undefined;

    const applyPreference = (rawTheme: unknown) => {
      cleanupTheme();
      cleanupTheme = applyTheme(normalizeThemePreference(rawTheme));
    };

    void getSettings()
      .then((settings) => {
        if (!active) return;
        if (!hasThemeEvent) applyPreference(settings?.theme);
        if (!hasLanguageEvent) applyOverlayLanguage(settings?.language);
      })
      .catch(() => {});

    const unlistenTheme = onEvent<ThemeChangedEvent>("theme_changed", (payload) => {
      if (!active) return;
      hasThemeEvent = true;
      applyPreference(payload.theme);
    });

    const unlistenLanguage = onEvent<LanguageChangedEvent>(
      "language_changed",
      (payload) => {
        if (!active) return;
        hasLanguageEvent = true;
        applyOverlayLanguage(payload.language);
      },
    );

    return () => {
      active = false;
      cleanupTheme();
      cleanupTheme = () => undefined;
      unlistenTheme.then((fn) => fn()).catch(() => {});
      unlistenLanguage.then((fn) => fn()).catch(() => {});
    };
  }, []);

  // Reuse the same event subscriptions as the main window so the widget
  // reflects recording state, audio level, timer, and results live,
  // without triggering history or stats reloads that the overlay does not use.
  useTauriEvents({ reloadData: false });
  return (
    // Transparent, click-through wrapper; only the pill itself is interactive.
    <div className="pointer-events-none flex h-screen w-screen items-center justify-center bg-transparent overflow-hidden p-2">
      <FloatingWidget alwaysRender />
    </div>
  );
}

const rootEl = document.getElementById("root");
if (rootEl) {
  ReactDOM.createRoot(rootEl).render(
    <React.StrictMode>
      <FloatingApp />
    </React.StrictMode>,
  );
}
