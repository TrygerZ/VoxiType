import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { LLMTab } from "./LLMTab";
import * as tauri from "../../lib/tauri";
import { useSettingsStore } from "../../stores/settingsStore";

describe("LLMTab", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it("calls testGroqApi with null when groqKeySet is true and input field is empty", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        llm_engine: "groq",
        groq_api_key: "",
        groq_api_key_set: true,
      },
      loaded: true,
      error: null,
    });

    const { container } = render(<LLMTab />);
    expect(container.querySelector(".text-green-600")).toBeNull();

    const btn = screen.getByRole("button", { name: "Test Connection" });
    expect(btn).toBeEnabled();
    await user.click(btn);

    await waitFor(() => {
      expect(tauri.testGroqApi).toHaveBeenCalledWith(null);
    });
    expect(tauri.testGroqApi).not.toHaveBeenCalledWith("");
  });

  it("tests Ollama readiness with the configured model and displays ready badge", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        llm_engine: "ollama",
        llm_model: "qwen2.5:3b",
      },
      loaded: true,
      error: null,
    });

    render(<LLMTab />);

    await user.click(screen.getByRole("button", { name: "Test Ollama" }));

    await waitFor(() => {
      expect(tauri.testOllama).toHaveBeenCalledWith("qwen2.5:3b");
    });
    expect(await screen.findByText("qwen2.5:3b ready")).toBeInTheDocument();
  });

  it("renders Groq model input and saves custom model on blur", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        llm_engine: "groq",
        llm_model: "llama-3.1-8b-instant",
        groq_api_key_set: true,
      },
      loaded: true,
      error: null,
    });

    render(<LLMTab />);

    const modelInput = screen.getByLabelText(/Groq Model/i);
    expect(modelInput).toHaveValue("llama-3.1-8b-instant");
    await user.clear(modelInput);
    await user.type(modelInput, "llama-3.3-70b-versatile");
    await user.tab();

    await waitFor(() => {
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "llm_model",
        "llama-3.3-70b-versatile",
      );
    });
  });

  it("does not persist empty or whitespace-only llm_model", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        llm_engine: "groq",
        llm_model: "llama-3.1-8b-instant",
      },
      loaded: true,
      error: null,
    });

    render(<LLMTab />);

    const modelInput = screen.getByLabelText(/Groq Model/i);
    await user.clear(modelInput);
    await user.type(modelInput, "   ");
    await user.tab();

    expect(tauri.updateSetting).not.toHaveBeenCalledWith("llm_model", "");
    expect(tauri.updateSetting).not.toHaveBeenCalledWith("llm_model", "   ");
  });

  it("resets llm_model to engine defaults when switching between ollama and groq", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        llm_engine: "ollama",
        llm_model: "qwen2.5:3b",
      },
      loaded: true,
      error: null,
    });

    render(<LLMTab />);

    const engineSelect = screen.getByRole("combobox", {
      name: "Formatter",
    });
    await user.selectOptions(engineSelect, "groq");

    await waitFor(() => {
      expect(tauri.updateSetting).toHaveBeenCalledWith("llm_engine", "groq");
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "llm_model",
        "llama-3.1-8b-instant",
      );
    });

    vi.clearAllMocks();
    await user.selectOptions(engineSelect, "ollama");

    await waitFor(() => {
      expect(tauri.updateSetting).toHaveBeenCalledWith("llm_engine", "ollama");
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "llm_model",
        "qwen2.5:3b",
      );
    });
  });
});
