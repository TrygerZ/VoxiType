import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { STTTab } from "./STTTab";
import * as tauri from "../../lib/tauri";
import { useOfflineStore } from "../../stores/offlineStore";
import { useSettingsStore } from "../../stores/settingsStore";

describe("STTTab", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useOfflineStore.getState().reset();
  });

  it("calls testSttProvider with null apiKey when key is saved and input is empty", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        stt_engine: "groq",
        stt_model: "whisper-large-v3-turbo",
        groq_api_key: "",
        groq_api_key_set: true,
      },
      loaded: true,
      error: null,
    });

    render(<STTTab />);

    expect(screen.getByPlaceholderText(/••••••••••••/)).toBeInTheDocument();
    const testButton = screen.getByRole("button", { name: "Test Connection" });
    expect(testButton).toBeEnabled();

    await user.click(testButton);

    await waitFor(() => {
      expect(tauri.testSttProvider).toHaveBeenCalledWith({
        provider: "groq",
        apiKey: null,
        baseUrl: null,
        model: "whisper-large-v3-turbo",
      });
    });
  });

  it("calls testSttProvider with explicit key when user inputs a key", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        stt_engine: "groq",
        groq_api_key: "",
        groq_api_key_set: true,
      },
      loaded: true,
      error: null,
    });

    render(<STTTab />);

    const keyInput = screen.getByPlaceholderText(/••••••••••••/);
    await user.clear(keyInput);
    await user.type(keyInput, "gsk_new_secret_key");

    const testButton = screen.getByRole("button", { name: "Test Connection" });
    await user.click(testButton);

    await waitFor(() => {
      expect(tauri.testSttProvider).toHaveBeenCalledWith({
        provider: "groq",
        apiKey: "gsk_new_secret_key",
        baseUrl: null,
        model: "whisper-large-v3-turbo",
      });
    });
  });

  it("disables test connection button when field is empty and key is not set", () => {
    useSettingsStore.setState({
      settings: {
        language: "en",
        stt_engine: "groq",
        groq_api_key: "",
        groq_api_key_set: false,
      },
      loaded: true,
      error: null,
    });

    render(<STTTab />);

    const testButton = screen.getByRole("button", { name: "Test Connection" });
    expect(testButton).toBeDisabled();
  });

  it("switches cloud providers, resets model to provider default, opens console URL, and never clears sibling keys", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        stt_engine: "groq",
        stt_model: "whisper-large-v3-turbo",
        groq_api_key: "",
        groq_api_key_set: true,
        deepgram_api_key: "",
        deepgram_api_key_set: false,
      },
      loaded: true,
      error: null,
    });

    render(<STTTab />);

    expect(screen.getByText("Free · Recommended")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Deepgram" }));

    await waitFor(() => {
      expect(tauri.updateSetting).toHaveBeenCalledWith("stt_engine", "deepgram");
      expect(tauri.updateSetting).toHaveBeenCalledWith("stt_model", "nova-3");
    });

    expect(tauri.updateSetting).not.toHaveBeenCalledWith("groq_api_key", "");
    expect(screen.getByText("Paid API")).toBeInTheDocument();
    expect(screen.getByPlaceholderText("dg_...")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Open Console" }));
    expect(tauri.openUrl).toHaveBeenCalledWith("https://console.deepgram.com/");
  });

  it("preserves last selected cloud provider when toggling Offline Local and back to Cloud API", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        stt_engine: "elevenlabs",
        stt_model: "scribe_v2",
      },
      loaded: true,
      error: null,
    });

    render(<STTTab />);

    await user.click(screen.getByRole("button", { name: "Offline Local" }));
    await waitFor(() => {
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "stt_engine",
        "whisper_cpp",
      );
    });

    await user.click(screen.getByRole("button", { name: "Cloud API" }));
    await waitFor(() => {
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "stt_engine",
        "elevenlabs",
      );
    });
  });

  it("supports OpenAI presets including whisper-1 (timestamps) and custom model input", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        stt_engine: "openai",
        stt_model: "gpt-4o-mini-transcribe",
        openai_api_key_set: true,
      },
      loaded: true,
      error: null,
    });

    render(<STTTab />);

    const modelSelect = screen.getByLabelText("Model");
    expect(screen.getByRole("option", { name: "whisper-1 (timestamps)" })).toBeInTheDocument();

    await user.selectOptions(modelSelect, "__custom__");

    const customInput = screen.getByPlaceholderText("Enter model ID");
    await user.clear(customInput);
    await user.type(customInput, "my-fine-tuned-whisper");
    await user.tab();

    await waitFor(() => {
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "stt_model",
        "my-fine-tuned-whisper",
      );
    });

    await user.click(screen.getByRole("button", { name: "Test Connection" }));
    await waitFor(() => {
      expect(tauri.testSttProvider).toHaveBeenCalledWith({
        provider: "openai",
        apiKey: null,
        baseUrl: null,
        model: "my-fine-tuned-whisper",
      });
    });
  });

  it("validates Custom OpenAI Base URL for SSRF/HTTPS and passes valid baseUrl to testSttProvider", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        stt_engine: "custom_openai",
        stt_model: "whisper-1",
        custom_stt_base_url: "",
        custom_stt_api_key_set: false,
      },
      loaded: true,
      error: null,
    });

    render(<STTTab />);

    const baseUrlInput = screen.getByLabelText(/^Base URL/i);
    const testButton = screen.getByRole("button", { name: "Test Connection" });
    expect(testButton).toBeDisabled();

    await user.type(baseUrlInput, "http://evil.com/v1");
    expect(screen.getByRole("alert")).toHaveTextContent(/HTTPS/i);
    expect(testButton).toBeDisabled();

    await user.clear(baseUrlInput);
    await user.type(baseUrlInput, "http://169.254.169.254/latest");
    expect(screen.getByRole("alert")).toHaveTextContent(/blocked for security/i);
    expect(testButton).toBeDisabled();

    await user.clear(baseUrlInput);
    await user.type(baseUrlInput, "https://stt.example.com/v1");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(testButton).toBeEnabled();

    await user.click(testButton);
    await waitFor(() => {
      expect(tauri.testSttProvider).toHaveBeenCalledWith({
        provider: "custom_openai",
        apiKey: null,
        baseUrl: "https://stt.example.com/v1",
        model: "whisper-1",
      });
    });
  });

  it("shows hotwords_on_auto_all switch and bias warning when stt_language is auto", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        stt_engine: "groq",
        stt_language: "auto",
        hotwords_on_auto_all: false,
      },
      loaded: true,
      error: null,
    });

    render(<STTTab />);

    const toggle = screen.getByRole("switch", {
      name: "Boost all dictionary words on Auto",
    });
    expect(toggle).toHaveAttribute("aria-checked", "false");
    expect(
      screen.queryByText(/may bias detection toward that language/i),
    ).not.toBeInTheDocument();

    await user.click(toggle);

    await waitFor(() => {
      expect(tauri.updateSetting).toHaveBeenCalledWith(
        "hotwords_on_auto_all",
        true,
      );
    });
    expect(
      screen.getByText(/may bias detection toward that language/i),
    ).toBeInTheDocument();
  });

  it("hides hotwords_on_auto_all switch when a specific language is selected", () => {
    useSettingsStore.setState({
      settings: {
        language: "en",
        stt_engine: "groq",
        stt_language: "en",
        hotwords_on_auto_all: true,
      },
      loaded: true,
      error: null,
    });

    render(<STTTab />);

    expect(
      screen.queryByRole("switch", {
        name: "Boost all dictionary words on Auto",
      }),
    ).not.toBeInTheDocument();
  });

  it("shows localized read-only browse placeholders for unset whisper paths", () => {
    useSettingsStore.setState({
      settings: {
        language: "id",
        stt_engine: "whisper_cpp",
      },
      loaded: true,
      error: null,
    });

    render(<STTTab />);

    const binaryInput = screen.getByPlaceholderText(
      "Pilih whisper-cli lewat Telusuri",
    );
    expect(binaryInput).toHaveValue("");
    expect(binaryInput).toHaveAttribute("readonly");

    const modelInput = screen.getByPlaceholderText(
      "Pilih ggml-*.bin lewat Telusuri",
    );
    expect(modelInput).toHaveValue("");
    expect(modelInput).toHaveAttribute("readonly");
  });

  it("renders OfflineModelManager with runtime CTA, catalog, collapsed BYO disclosure, and threads input", async () => {
    vi.mocked(tauri.getOfflineCatalog).mockResolvedValueOnce({
      mode: "managed_server",
      server_running: false,
      server_port: null,
      active_runtime_id: null,
      active_model_id: null,
      runtimes: [
        {
          id: "win-cpu",
          name: "whisper-server (CPU)",
          platform: "windows",
          accelerator: "cpu",
          version: "v1.7.0",
          size_bytes: 12_000_000,
          installed: false,
          partial_bytes: 0,
          active: false,
          available_for_platform: true,
        },
      ],
      models: [
        {
          id: "base",
          name: "Base",
          filename: "ggml-base.bin",
          size_bytes: 148_000_000,
          ram_mb: 390,
          quantization: "F16",
          recommended: true,
          installed: false,
          partial_bytes: 0,
          active: false,
        },
      ],
    });
    useSettingsStore.setState({
      settings: {
        language: "en",
        stt_engine: "whisper_cpp",
        whisper_cpp_threads: 6,
      },
      loaded: true,
      error: null,
    });

    const { container } = render(<STTTab />);

    expect(
      await screen.findByRole("button", { name: "Install Runtime" }),
    ).toBeInTheDocument();
    expect(screen.getByText("Speech Models (GGML Catalog)")).toBeInTheDocument();
    expect(screen.getByText("Base")).toBeInTheDocument();

    const byoDetails = container.querySelector("details");
    expect(byoDetails).not.toBeNull();
    expect(byoDetails).not.toHaveAttribute("open");
    expect(byoDetails).toHaveTextContent("Advanced: Bring Your Own whisper-cli");

    const binaryInput = screen.getByPlaceholderText("Select whisper-cli via Browse");
    const modelInput = screen.getByPlaceholderText("Select ggml-*.bin via Browse");
    expect(byoDetails?.contains(binaryInput)).toBe(true);
    expect(byoDetails?.contains(modelInput)).toBe(true);

    const threadsInput = screen.getByLabelText("Threads");
    expect(threadsInput).toHaveValue(6);
    expect(byoDetails?.contains(threadsInput)).toBe(false);
  });
});
