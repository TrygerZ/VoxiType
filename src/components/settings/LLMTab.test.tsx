import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { LLMTab } from "./LLMTab";
import * as tauri from "../../lib/tauri";
import { useSettingsStore } from "../../stores/settingsStore";

describe("LLMTab", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useSettingsStore.setState({
      settings: {
        language: "en",
        llm_engine: "off",
      },
      loaded: true,
      error: null,
    });
  });

  it("defaults to off engine and configures groq defaults when switching to openai_compatible", async () => {
    const user = userEvent.setup();
    render(<LLMTab />);

    const engineSelect = screen.getByRole("combobox", { name: "Formatter" });
    expect(engineSelect).toHaveValue("off");
    expect(
      screen.queryByRole("button", { name: "Test Connection" }),
    ).not.toBeInTheDocument();

    await user.selectOptions(engineSelect, "openai_compatible");

    await waitFor(() => {
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "llm_engine",
        "openai_compatible",
      );
      expect(tauri.updateSetting).toHaveBeenCalledWith("llm_provider", "groq");
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "llm_base_url",
        "https://api.groq.com/openai/v1",
      );
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "llm_model",
        "llama-3.1-8b-instant",
      );
    });
  });

  it("renders grouped cloud and local presets and switches to local ollama", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        llm_engine: "openai_compatible",
        llm_provider: "groq",
        llm_base_url: "https://api.groq.com/openai/v1",
        llm_model: "llama-3.1-8b-instant",
        groq_api_key_set: true,
      },
      loaded: true,
      error: null,
    });

    const { container } = render(<LLMTab />);

    const optgroups = Array.from(container.querySelectorAll("optgroup")).map(
      (g) => g.getAttribute("label"),
    );
    expect(optgroups).toEqual(["Cloud Presets", "Local Presets"]);

    const baseUrlInput = screen.getByLabelText("Base URL");
    expect(baseUrlInput).toHaveAttribute("readonly");

    const presetSelect = screen.getByLabelText("Provider Preset");
    await user.selectOptions(presetSelect, "local_ollama");

    await waitFor(() => {
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "llm_provider",
        "local_ollama",
      );
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "llm_base_url",
        "http://localhost:11434/v1",
      );
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "llm_model",
        "qwen2.5:3b",
      );
    });
  });

  it("reuses Groq STT API key by default and toggles to separate LLM key input", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        llm_engine: "openai_compatible",
        llm_provider: "groq",
        llm_base_url: "https://api.groq.com/openai/v1",
        llm_model: "llama-3.1-8b-instant",
        llm_reuse_stt_key: true,
        groq_api_key_set: true,
      },
      loaded: true,
      error: null,
    });

    render(<LLMTab />);

    expect(screen.getByText("Using Groq STT key")).toBeInTheDocument();
    expect(screen.queryByLabelText("Groq API Key")).not.toBeInTheDocument();

    const testBtn = screen.getByRole("button", { name: "Test Connection" });
    expect(testBtn).toBeEnabled();
    await user.click(testBtn);

    await waitFor(() => {
      expect(tauri.testLlmProvider).toHaveBeenCalledWith({
        engine: "openai_compatible",
        provider: "groq",
        apiKey: null,
        baseUrl: "https://api.groq.com/openai/v1",
        model: "llama-3.1-8b-instant",
        reuseSttKey: true,
      });
    });

    const reuseSwitch = screen.getByRole("switch", {
      name: "Reuse STT API key (Groq)",
    });
    await user.click(reuseSwitch);
    expect(tauri.updateSetting).toHaveBeenCalledWith(
      "llm_reuse_stt_key",
      false,
    );
  });

  it("blocks Fetch Models and Test Connection on SSRF-invalid Base URL", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        llm_engine: "openai_compatible",
        llm_provider: "custom_cloud",
        llm_base_url: "https://api.example.com/v1",
        llm_model: "my-model",
        custom_llm_api_key_set: true,
      },
      loaded: true,
      error: null,
    });

    render(<LLMTab />);

    const urlInput = screen.getByLabelText("Base URL");
    await user.clear(urlInput);
    await user.type(urlInput, "http://evil.com/v1");
    await user.tab();

    expect(screen.getByRole("alert")).toHaveTextContent(/must use HTTPS/i);
    expect(
      screen.getByRole("button", { name: "Fetch Models" }),
    ).toBeDisabled();
    expect(
      screen.getByRole("button", { name: "Test Connection" }),
    ).toBeDisabled();
    expect(tauri.updateSetting).not.toHaveBeenCalledWith(
      "llm_base_url",
      "http://evil.com/v1",
    );
  });

  it("enforces loopback-only Base URL for local presets", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        llm_engine: "openai_compatible",
        llm_provider: "local_ollama",
        llm_base_url: "http://localhost:11434/v1",
        llm_model: "qwen2.5:3b",
      },
      loaded: true,
      error: null,
    });

    render(<LLMTab />);

    const urlInput = screen.getByLabelText("Base URL");
    await user.clear(urlInput);
    await user.type(urlInput, "https://remote.example.com/v1");
    await user.tab();

    expect(screen.getByRole("alert")).toHaveTextContent(/loopback address/i);
    expect(
      screen.getByRole("button", { name: "Test Connection" }),
    ).toBeDisabled();
  });

  it("fetches models and shows inline helper when empty list is returned", async () => {
    const user = userEvent.setup();
    vi.mocked(tauri.fetchLlmModels).mockResolvedValueOnce([
      "llama-3.3-70b-versatile",
      "mixtral-8x7b",
    ]);
    useSettingsStore.setState({
      settings: {
        language: "en",
        llm_engine: "openai_compatible",
        llm_provider: "groq",
        llm_base_url: "https://api.groq.com/openai/v1",
        llm_model: "llama-3.1-8b-instant",
        llm_reuse_stt_key: true,
        groq_api_key_set: true,
      },
      loaded: true,
      error: null,
    });

    render(<LLMTab />);

    const fetchBtn = screen.getByRole("button", { name: "Fetch Models" });
    await user.click(fetchBtn);

    await waitFor(() => {
      expect(tauri.fetchLlmModels).toHaveBeenCalledWith({
        engine: "openai_compatible",
        provider: "groq",
        apiKey: null,
        baseUrl: "https://api.groq.com/openai/v1",
        reuseSttKey: true,
      });
    });

    expect(
      await screen.findByRole("option", { name: "mixtral-8x7b" }),
    ).toBeInTheDocument();

    vi.mocked(tauri.fetchLlmModels).mockResolvedValueOnce([]);
    await user.click(fetchBtn);

    expect(
      await screen.findByText(
        "No models returned. Enter a model ID manually below.",
      ),
    ).toBeInTheDocument();
  });

  it("saves custom model on blur and rejects empty whitespace model inline without IPC write", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        llm_engine: "openai_compatible",
        llm_provider: "groq",
        llm_base_url: "https://api.groq.com/openai/v1",
        llm_model: "llama-3.1-8b-instant",
        llm_reuse_stt_key: true,
        groq_api_key_set: true,
      },
      loaded: true,
      error: null,
    });

    render(<LLMTab />);

    const modelInput = screen.getByLabelText("Model");
    await user.clear(modelInput);
    await user.type(modelInput, "llama-3.3-70b-versatile");
    await user.tab();

    await waitFor(() => {
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "llm_model",
        "llama-3.3-70b-versatile",
      );
    });

    vi.clearAllMocks();
    await user.clear(modelInput);
    await user.type(modelInput, "   ");
    await user.tab();

    expect(screen.getByRole("alert")).toHaveTextContent(
      "Model name cannot be empty.",
    );
    expect(tauri.updateSetting).not.toHaveBeenCalledWith("llm_model", "");
    expect(tauri.updateSetting).not.toHaveBeenCalledWith("llm_model", "   ");
  });

  it("supports Anthropic Claude engine with console link and testLlmProvider", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        llm_engine: "anthropic",
        llm_provider: "anthropic",
        llm_model: "claude-haiku-4-5",
        anthropic_api_key_set: true,
      },
      loaded: true,
      error: null,
    });

    render(<LLMTab />);

    expect(
      screen.getByLabelText("Anthropic Claude API Key"),
    ).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Open Console" }));
    expect(tauri.openUrl).toHaveBeenCalledWith(
      "https://console.anthropic.com/settings/keys",
    );

    await user.click(screen.getByRole("button", { name: "Test Connection" }));
    await waitFor(() => {
      expect(tauri.testLlmProvider).toHaveBeenCalledWith({
        engine: "anthropic",
        provider: "anthropic",
        apiKey: null,
        baseUrl: null,
        model: "claude-haiku-4-5",
        reuseSttKey: false,
      });
    });
  });

  it("sets anthropic provider and default claude-haiku-4-5 when switching engine to anthropic", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        llm_engine: "openai_compatible",
        llm_provider: "groq",
        llm_model: "llama-3.1-8b-instant",
      },
      loaded: true,
      error: null,
    });

    render(<LLMTab />);

    const engineSelect = screen.getByRole("combobox", { name: "Formatter" });
    await user.selectOptions(engineSelect, "anthropic");

    await waitFor(() => {
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "llm_engine",
        "anthropic",
      );
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "llm_provider",
        "anthropic",
      );
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "llm_model",
        "claude-haiku-4-5",
      );
    });
  });

  it("does not snap back to stale model ID when switching to an empty-default preset", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        llm_engine: "openai_compatible",
        llm_provider: "groq",
        llm_model: "llama-3.1-8b-instant",
        groq_api_key_set: true,
      },
      loaded: true,
      error: null,
    });

    render(<LLMTab />);

    const presetSelect = screen.getByRole("combobox", { name: "Provider Preset" });
    await user.selectOptions(presetSelect, "local_lm_studio");

    await waitFor(() => {
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "llm_provider",
        "local_lm_studio",
      );
    });
    expect(screen.getByLabelText("Model")).toHaveValue("");
  });
});
