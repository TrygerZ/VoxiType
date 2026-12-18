import { describe, expect, it, vi, beforeEach } from "vitest";
import { render, screen, fireEvent } from "@testing-library/react";

import { LANGUAGES, filterLanguages, findLanguage, getLanguageLabel } from "./languages";
import {
  ENCRYPTED_API_KEY_KEYS,
  LLM_PROVIDER_PRESETS,
  STT_PROVIDERS,
  getLlmPreset,
  getSttProvider,
  validateApiBaseUrl,
} from "./providers";
import { LanguageSelect } from "../components/ui/LanguageSelect";
import { useSettingsStore } from "../stores/settingsStore";
import * as tauri from "./tauri";

describe("v0.9.0 U2.6 languages catalog", () => {
  it("contains all 30 canonical ISO 639-1 languages and filters by code, English, and native name", () => {
    expect(LANGUAGES).toHaveLength(30);
    const codes = LANGUAGES.map((l) => l.code);
    for (const expected of ["id", "en", "ms", "zh", "ja", "ko", "es", "fr", "de", "ar", "hi", "tl", "hu"]) {
      expect(codes).toContain(expected);
    }

    expect(findLanguage("ja")?.name).toBe("Japanese");
    expect(getLanguageLabel("ja")).toContain("Japanese");
    expect(filterLanguages("nihongo").length + filterLanguages("日本語").length).toBeGreaterThan(0);
    expect(filterLanguages("es").some((l) => l.code === "es")).toBe(true);
  });
});

describe("v0.9.0 U2.6 providers catalog and URL validation", () => {
  it("defines all 14 encrypted keys, 6 STT providers, and 13 LLM presets", () => {
    expect(ENCRYPTED_API_KEY_KEYS).toHaveLength(14);
    expect(STT_PROVIDERS).toHaveLength(6);
    expect(getSttProvider("groq")?.tier).toBe("free_recommended");
    expect(getSttProvider("openai")?.defaultModel).toBe("gpt-4o-mini-transcribe");
    expect(getSttProvider("openai")?.supportsCustomModel).toBe(true);
    expect(getSttProvider("custom_openai")?.requiresBaseUrl).toBe(true);

    expect(LLM_PROVIDER_PRESETS).toHaveLength(13);
    expect(getLlmPreset("groq")?.canReuseSttKey).toBe("groq");
    expect(getLlmPreset("openai")?.canReuseSttKey).toBe("openai");
    expect(getLlmPreset("local_ollama")?.baseUrl).toBe("http://localhost:11434/v1");
    expect(getLlmPreset("local_ollama")?.isLocal).toBe(true);
    expect(getLlmPreset("anthropic")?.engine).toBe("anthropic");
  });

  it("validates API base URLs against non-loopback http and link-local addresses", () => {
    expect(validateApiBaseUrl("https://api.openai.com/v1")).toBe("ok");
    expect(validateApiBaseUrl("http://localhost:11434/v1")).toBe("ok");
    expect(validateApiBaseUrl("http://127.0.0.1:8080/v1")).toBe("ok");
    expect(validateApiBaseUrl("http://[::1]:1234/v1")).toBe("ok");
    expect(validateApiBaseUrl("http://evil.example.com/v1")).toBe("https_required");
    expect(validateApiBaseUrl("https://169.254.169.254/latest")).toBe("forbidden_host");
    expect(validateApiBaseUrl("https://api.openai.com/v1", true)).toBe("loopback_required");
    expect(validateApiBaseUrl("   ")).toBe("empty");
  });
});

describe("v0.9.0 U2.6 settingsStore multi-provider key masking", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useSettingsStore.setState({ settings: {}, loaded: true, error: null });
  });

  it("masks every encrypted provider key without touching sibling keys", async () => {
    useSettingsStore.setState({
      settings: { groq_api_key: "", groq_api_key_set: true },
      loaded: true,
      error: null,
    });

    await useSettingsStore.getState().update("elevenlabs_api_key", "xi-secret-123");

    const state = useSettingsStore.getState().settings;
    expect(state.elevenlabs_api_key).toBe("");
    expect(state.elevenlabs_api_key_set).toBe(true);
    expect(state.groq_api_key_set).toBe(true);
    expect(tauri.updateSetting).toHaveBeenCalledWith("elevenlabs_api_key", "xi-secret-123");
  });
});

describe("v0.9.0 U2.6 LanguageSelect combobox", () => {
  it("opens, filters by query, supports Universal/Auto options, and selects via keyboard", () => {
    const onChange = vi.fn();
    render(
      <LanguageSelect
        label="Speech Language"
        value="auto"
        includeAuto
        includeUniversal
        onChange={onChange}
      />,
    );

    const trigger = screen.getByRole("combobox");
    expect(trigger).toHaveAttribute("aria-expanded", "false");

    fireEvent.click(trigger);
    expect(trigger).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("listbox")).toBeInTheDocument();

    const search = screen.getByRole("textbox");
    fireEvent.change(search, { target: { value: "Japanese" } });
    const options = screen.getAllByRole("option");
    expect(options).toHaveLength(1);
    expect(options[0]).toHaveTextContent(/Japanese/i);

    fireEvent.keyDown(search, { key: "Enter" });
    expect(onChange).toHaveBeenCalledWith("ja");
    expect(trigger).toHaveAttribute("aria-expanded", "false");
  });
});
