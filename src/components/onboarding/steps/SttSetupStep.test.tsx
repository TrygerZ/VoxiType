import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { t } from "../../../lib/i18n";
import * as tauri from "../../../lib/tauri";
import { useOfflineStore } from "../../../stores/offlineStore";
import { useSettingsStore } from "../../../stores/settingsStore";
import { SttSetupStep } from "./SttSetupStep";

describe("SttSetupStep", () => {
  const defaultProps = {
    step: "stt_setup" as const,
    currentStepIdx: 3,
    t,
    error: "",
    busy: false,
    sttEngine: "groq" as const,
    sttLanguage: "auto",
    sttModel: "whisper-large-v3-turbo",
    customBaseUrl: "",
    apiKey: "",
    apiKeySet: false,
    aiFormat: "off" as const,
    whisperBinary: "",
    whisperModel: "",
    whisperThreads: 4,
    onEngineChange: vi.fn(),
    onLanguageChange: vi.fn(),
    onModelIdChange: vi.fn(),
    onCustomBaseUrlChange: vi.fn(),
    onApiKeyChange: vi.fn(),
    onAiFormatChange: vi.fn(),
    onSave: vi.fn(),
    onThreadsChange: vi.fn(),
    onBinaryChange: vi.fn(),
    onModelChange: vi.fn(),
    onBack: vi.fn(),
    onSkip: vi.fn(),
  };

  beforeEach(() => {
    vi.clearAllMocks();
    useOfflineStore.getState().reset();
    useSettingsStore.setState({ settings: {}, loaded: true, error: null });
  });

  it("exposes the 30-language searchable combobox with an accessible name", () => {
    render(<SttSetupStep {...defaultProps} />);

    expect(
      screen.getByRole("combobox", { name: t("onboarding.stt.language") }),
    ).toBeInTheDocument();
  });

  it("shows existing saved key badge when apiKeySet is true, tests via testSttProvider, and wraps whisper.cpp guide in details", async () => {
    const user = userEvent.setup();
    vi.mocked(tauri.testSttProvider).mockResolvedValueOnce(undefined);

    const { rerender } = render(<SttSetupStep {...defaultProps} apiKeySet />);

    expect(
      screen.getByText(/Existing key saved - leave blank to keep/i),
    ).toBeInTheDocument();
    const testBtn = screen.getByRole("button", { name: t("onboarding.stt.test") });
    expect(testBtn).toBeEnabled();
    await user.click(testBtn);
    await waitFor(() => {
      expect(tauri.testSttProvider).toHaveBeenCalledWith({
        provider: "groq",
        apiKey: null,
        baseUrl: null,
        model: "whisper-large-v3-turbo",
      });
    });

    rerender(<SttSetupStep {...defaultProps} sttEngine="whisper_cpp" />);
    const details = document.querySelector("details");
    expect(details).not.toBeNull();
    expect(details).not.toHaveAttribute("open");
    expect(
      screen.getByPlaceholderText(t("settings.stt.binary_placeholder")),
    ).toBeInTheDocument();
    expect(
      screen.getByPlaceholderText(t("settings.stt.model_placeholder")),
    ).toBeInTheDocument();
  });

  it("blocks Save on empty Groq key, clears error on typing, and allows saved key or Skip", async () => {
    const user = userEvent.setup();
    const onSave = vi.fn();
    const onSkip = vi.fn();
    const onApiKeyChange = vi.fn();

    const { rerender } = render(
      <SttSetupStep
        {...defaultProps}
        onSave={onSave}
        onSkip={onSkip}
        onApiKeyChange={onApiKeyChange}
      />,
    );

    await user.click(screen.getByRole("button", { name: t("onboarding.stt.save") }));
    expect(onSave).not.toHaveBeenCalled();
    expect(screen.getByRole("alert")).toHaveTextContent(
      "Enter a Groq API key first.",
    );

    await user.type(
      screen.getByLabelText(t("onboarding.stt.groq.api_key")),
      "g",
    );
    expect(onApiKeyChange).toHaveBeenCalled();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: t("onboarding.stt.skip") }));
    expect(onSkip).toHaveBeenCalledOnce();

    rerender(
      <SttSetupStep
        {...defaultProps}
        apiKey="gsk_valid_key"
        onSave={onSave}
        onSkip={onSkip}
      />,
    );
    await user.click(screen.getByRole("button", { name: t("onboarding.stt.save") }));
    expect(onSave).toHaveBeenCalledTimes(1);

    rerender(
      <SttSetupStep
        {...defaultProps}
        apiKey=""
        apiKeySet
        onSave={onSave}
        onSkip={onSkip}
      />,
    );
    await user.click(screen.getByRole("button", { name: t("onboarding.stt.save") }));
    expect(onSave).toHaveBeenCalledTimes(2);
  });

  it("supports switching Cloud providers, validates Custom OpenAI Base URL, and toggles inline AI Formatting choices", async () => {
    const user = userEvent.setup();
    const onEngineChange = vi.fn();
    const onAiFormatChange = vi.fn();
    const onSave = vi.fn();

    const { rerender } = render(
      <SttSetupStep
        {...defaultProps}
        onEngineChange={onEngineChange}
        onAiFormatChange={onAiFormatChange}
        onSave={onSave}
      />,
    );

    // Groq allows Follow Cloud Provider AI formatting
    const cloudFormatRadio = screen.getByRole("radio", {
      name: /Cloud LLM \(Groq\)/i,
    });
    expect(cloudFormatRadio).toBeEnabled();
    await user.click(cloudFormatRadio);
    expect(onAiFormatChange).toHaveBeenCalledWith("cloud");

    // Switching to ElevenLabs disables Follow Cloud Provider
    await user.click(screen.getByRole("button", { name: "ElevenLabs" }));
    expect(onEngineChange).toHaveBeenCalledWith("elevenlabs");

    rerender(
      <SttSetupStep
        {...defaultProps}
        sttEngine="elevenlabs"
        sttModel="scribe_v2"
        onEngineChange={onEngineChange}
        onAiFormatChange={onAiFormatChange}
        onSave={onSave}
      />,
    );
    expect(
      screen.getByRole("radio", { name: /Cloud LLM/i }),
    ).toBeDisabled();

    // Custom OpenAI rejects non-HTTPS remote URL on Save
    rerender(
      <SttSetupStep
        {...defaultProps}
        sttEngine="custom_openai"
        sttModel="whisper-1"
        customBaseUrl="http://evil.example.com/v1"
        onEngineChange={onEngineChange}
        onAiFormatChange={onAiFormatChange}
        onSave={onSave}
      />,
    );
    await user.click(screen.getByRole("button", { name: t("onboarding.stt.save") }));
    expect(onSave).not.toHaveBeenCalled();
    expect(screen.getByRole("alert")).toHaveTextContent(
      t("validation.url_https_required"),
    );

    // Offline tab switches engine to whisper_cpp
    await user.click(
      screen.getByRole("tab", { name: t("onboarding.stt.tab_offline") }),
    );
    expect(onEngineChange).toHaveBeenCalledWith("whisper_cpp");
  });

  it("renders compact OfflineModelManager on Offline tab, skips BYO check when ready, and validates BYO when not ready", async () => {
    const user = userEvent.setup();
    const onSave = vi.fn();

    vi.mocked(tauri.getOfflineCatalog).mockResolvedValueOnce({
      mode: "managed_server",
      server_running: false,
      server_port: null,
      active_runtime_id: "win-cpu",
      active_model_id: "base",
      runtimes: [
        {
          id: "win-cpu",
          name: "whisper-server (CPU)",
          platform: "windows",
          accelerator: "cpu",
          version: "v1.7.0",
          size_bytes: 12_000_000,
          installed: true,
          partial_bytes: 0,
          active: true,
          available_for_platform: true,
        },
      ],
      models: [
        {
          id: "tiny",
          name: "Tiny",
          filename: "ggml-tiny.bin",
          size_bytes: 75_000_000,
          ram_mb: 270,
          quantization: "F16",
          recommended: false,
          installed: false,
          partial_bytes: 0,
          active: false,
        },
        {
          id: "base",
          name: "Base",
          filename: "ggml-base.bin",
          size_bytes: 148_000_000,
          ram_mb: 390,
          quantization: "F16",
          recommended: true,
          installed: true,
          partial_bytes: 0,
          active: true,
        },
        {
          id: "small",
          name: "Small",
          filename: "ggml-small.bin",
          size_bytes: 466_000_000,
          ram_mb: 850,
          quantization: "F16",
          recommended: false,
          installed: false,
          partial_bytes: 0,
          active: false,
        },
      ],
    });

    const { unmount } = render(
      <SttSetupStep
        {...defaultProps}
        sttEngine="whisper_cpp"
        onSave={onSave}
      />,
    );

    expect(await screen.findByText("Base")).toBeInTheDocument();
    expect(screen.getByText("Tiny")).toBeInTheDocument();
    expect(screen.queryByText("Small")).not.toBeInTheDocument();
    expect(
      screen.getByText(t("offline.models.view_all_hint")),
    ).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: t("onboarding.stt.save") }));
    expect(onSave).toHaveBeenCalledTimes(1);

    // Remounting with a not-ready catalog restores BYO path validation.
    unmount();
    vi.mocked(tauri.getOfflineCatalog).mockResolvedValueOnce({
      mode: "byo_cli",
      server_running: false,
      server_port: null,
      active_runtime_id: null,
      active_model_id: null,
      runtimes: [],
      models: [],
    });
    useOfflineStore.getState().reset();
    render(
      <SttSetupStep
        {...defaultProps}
        sttEngine="whisper_cpp"
        onSave={onSave}
      />,
    );
    await waitFor(() => {
      expect(useOfflineStore.getState().catalog?.mode).toBe("byo_cli");
    });
    await user.click(screen.getByRole("button", { name: t("onboarding.stt.save") }));
    expect(onSave).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("alert")).toHaveTextContent(
      t("onboarding.stt.offline.binary_required"),
    );
  });
});
