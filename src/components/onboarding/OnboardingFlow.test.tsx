import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { OnboardingFlow } from "./OnboardingFlow";
import * as tauri from "../../lib/tauri";
import { useAppStore } from "../../stores/appStore";
import { useOfflineStore } from "../../stores/offlineStore";
import { useSettingsStore } from "../../stores/settingsStore";
import type {
  TranscriptionCompleteEvent,
  TranscriptionErrorEvent,
} from "../../types/events";

describe("OnboardingFlow", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useOfflineStore.getState().reset();
    useSettingsStore.setState({ settings: {}, loaded: true, error: null });
    useAppStore.setState({ state: "idle" });
  });

  it("renders the welcome step with inline quick preferences and 7-step progress", () => {
    render(<OnboardingFlow onComplete={vi.fn()} />);

    expect(
      screen.getByRole("heading", { name: "Welcome to VoxiType" }),
    ).toBeInTheDocument();
    expect(screen.getByText("Step 1 of 7")).toBeInTheDocument();
    expect(
      screen.getByRole("combobox", { name: "Language" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("switch", { name: "Recording sounds" }),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Light" })).toBeInTheDocument();
  });

  it("advances directly from welcome to microphone (no quick_settings step)", async () => {
    const user = userEvent.setup();
    render(<OnboardingFlow onComplete={vi.fn()} />);

    await user.click(screen.getByRole("button", { name: "Start Setup" }));

    expect(
      screen.getByRole("heading", { name: "Choose a microphone" }),
    ).toBeInTheDocument();
    expect(screen.getByText("Step 2 of 7")).toBeInTheDocument();
  });

  it("calls onComplete when welcome is skipped", async () => {
    const user = userEvent.setup();
    const onComplete = vi.fn();
    render(<OnboardingFlow onComplete={onComplete} />);

    await user.click(screen.getByRole("button", { name: "Skip" }));

    expect(onComplete).toHaveBeenCalledOnce();
  });

  it("dispatches only one save when the welcome primary button is double-clicked", async () => {
    const user = userEvent.setup();
    vi.mocked(tauri.updateSetting).mockReturnValueOnce(new Promise(() => {}));

    render(<OnboardingFlow onComplete={vi.fn()} />);

    const startButton = screen.getByRole("button", { name: "Start Setup" });
    await user.click(startButton);
    await user.click(startButton);

    expect(tauri.updateSetting).toHaveBeenCalledTimes(1);
    expect(tauri.updateSetting).toHaveBeenCalledWith("language", "en");
  });

  it("follows 7-step order welcome -> microphone -> data_directory -> stt_setup and surfaces mic save error", async () => {
    const user = userEvent.setup();
    vi.mocked(tauri.getMicrophones).mockResolvedValue([
      { id: "mic-1", name: "Studio Mic", is_default: true },
    ]);
    useSettingsStore.setState({
      settings: { language: "en", stt_engine: "groq" },
      loaded: true,
      error: null,
    });

    render(<OnboardingFlow onComplete={vi.fn()} />);

    await user.click(screen.getByRole("button", { name: "Start Setup" }));
    expect(
      screen.getByRole("heading", { name: "Choose a microphone" }),
    ).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Save & continue" }));
    expect(
      screen.getByRole("heading", { name: "Choose data folder" }),
    ).toBeInTheDocument();
    expect(screen.getByText("Step 3 of 7")).toBeInTheDocument();

    await user.click(
      screen.getByRole("button", { name: "Use Default & Skip" }),
    );
    expect(
      screen.getByRole("heading", { name: "Choose transcription setup" }),
    ).toBeInTheDocument();
    expect(screen.getByText("Step 4 of 7")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Back" }));
    expect(
      screen.getByRole("heading", { name: "Choose data folder" }),
    ).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Back" }));
    expect(
      screen.getByRole("heading", { name: "Choose a microphone" }),
    ).toBeInTheDocument();

    vi.mocked(tauri.updateSetting).mockRejectedValueOnce(
      new Error("Mic write failed"),
    );
    await user.click(screen.getByRole("button", { name: "Save & continue" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Mic write failed",
    );
  });

  it("maps legacy quick_settings resume step safely to welcome", () => {
    useSettingsStore.setState({
      settings: {
        language: "en",
        onboarding_resume_step: "quick_settings",
      },
      loaded: true,
      error: null,
    });

    render(<OnboardingFlow onComplete={vi.fn()} />);

    expect(
      screen.getByRole("heading", { name: "Welcome to VoxiType" }),
    ).toBeInTheDocument();
    expect(screen.getByText("Step 1 of 7")).toBeInTheDocument();
  });

  it("resumes at stt_setup after data directory restart and saves Cloud LLM preset when Follow Cloud Provider is chosen", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        onboarding_resume_step: "stt_setup",
        stt_engine: "groq",
        stt_language: "auto",
      },
      loaded: true,
      error: null,
    });

    render(<OnboardingFlow onComplete={vi.fn()} />);

    expect(
      screen.getByRole("heading", { name: "Choose transcription setup" }),
    ).toBeInTheDocument();
    expect(screen.getByText("Step 4 of 7")).toBeInTheDocument();

    await user.type(screen.getByLabelText("Groq API Key"), "gsk_test_123");
    await user.click(
      screen.getByRole("radio", { name: /Cloud LLM \(Groq\)/i }),
    );
    await user.click(screen.getByRole("button", { name: "Save & Continue" }));

    expect(tauri.updateSetting).toHaveBeenCalledWith("stt_engine", "groq");
    expect(tauri.updateSetting).toHaveBeenCalledWith(
      "groq_api_key",
      "gsk_test_123",
    );
    expect(tauri.updateSetting).toHaveBeenCalledWith(
      "stt_model",
      "whisper-large-v3-turbo",
    );
    expect(tauri.updateSetting).toHaveBeenCalledWith(
      "llm_engine",
      "openai_compatible",
    );
    expect(tauri.updateSetting).toHaveBeenCalledWith("llm_provider", "groq");
    expect(tauri.updateSetting).toHaveBeenCalledWith(
      "llm_base_url",
      "https://api.groq.com/openai/v1",
    );
    expect(tauri.updateSetting).toHaveBeenCalledWith("llm_reuse_stt_key", true);
    expect(tauri.updateSetting).toHaveBeenCalledWith(
      "llm_model",
      "llama-3.1-8b-instant",
    );
    expect(screen.getByRole("heading", { name: "Hotkey" })).toBeInTheDocument();
  });

  it("supports Manual Record/Stop, distinct processing spinner, error retry, and Complete summary", async () => {
    const user = userEvent.setup();
    const onComplete = vi.fn();
    let emitComplete: ((event: TranscriptionCompleteEvent) => void) | undefined;
    let emitError: ((event: TranscriptionErrorEvent) => void) | undefined;

    vi.mocked(tauri.onEvent).mockImplementation(async (eventName, handler) => {
      if (eventName === "transcription_complete") {
        emitComplete = handler as (event: TranscriptionCompleteEvent) => void;
      }
      if (eventName === "transcription_error") {
        emitError = handler as (event: TranscriptionErrorEvent) => void;
      }
      return () => undefined;
    });

    useSettingsStore.setState({
      settings: {
        language: "en",
        onboarding_resume_step: "smoke_test",
        mic_device: "Shure MV7",
        stt_engine: "openai",
        stt_language: "en",
        llm_engine: "openai_compatible",
        llm_provider: "openai",
        llm_model: "gpt-4o-mini",
      },
      loaded: true,
      error: null,
    });

    render(<OnboardingFlow onComplete={onComplete} />);

    expect(
      screen.getByRole("heading", { name: "Try your dictation" }),
    ).toBeInTheDocument();
    expect(screen.getByText("Step 6 of 7")).toBeInTheDocument();

    // Start manual recording
    const recordBtn = screen.getByRole("button", { name: "Record Test" });
    await user.click(recordBtn);
    expect(tauri.startRecording).toHaveBeenCalledOnce();

    // Recording state shows Stop Recording button
    act(() => {
      useAppStore.setState({ state: "recording" });
    });
    const stopBtn = screen.getByRole("button", { name: "Stop Recording" });
    await user.click(stopBtn);
    expect(tauri.stopRecording).toHaveBeenCalledOnce();

    // Processing state displays spinner & transcribing copy and disables Continue
    act(() => {
      useAppStore.setState({ state: "processing" });
    });
    expect(screen.getByText("Transcribing your speech...")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Continue" })).toBeDisabled();

    // Transcription error surfaces actionable alert
    act(() => {
      useAppStore.setState({ state: "error" });
      emitError?.({ message: "Mic disconnected", code: "AudioError" });
    });
    expect(screen.getByRole("alert")).toHaveTextContent("Mic disconnected");

    // Successful transcription clears error and enables Continue
    act(() => {
      useAppStore.setState({ state: "idle" });
      emitComplete?.({
        id: "t-1",
        text: "Testing VoxiType voice dictation.",
        word_count: 4,
        duration_ms: 1200,
        injected: true,
        app_context: null,
      });
    });
    expect(
      screen.getByText("Testing VoxiType voice dictation."),
    ).toBeInTheDocument();
    const continueBtn = screen.getByRole("button", { name: "Continue" });
    expect(continueBtn).toBeEnabled();
    await user.click(continueBtn);

    // Step 7 Complete summary shows Mic, STT Provider + Language, AI Formatting, Hotkey
    expect(
      screen.getByRole("heading", { name: "All set!" }),
    ).toBeInTheDocument();
    expect(screen.getByText("Step 7 of 7")).toBeInTheDocument();
    expect(screen.getByText("Shure MV7")).toBeInTheDocument();
    expect(screen.getByText("OpenAI (English)")).toBeInTheDocument();
    expect(screen.getByText("OpenAI (gpt-4o-mini)")).toBeInTheDocument();

    // Back returns to smoke_test, then Skip -> Start using clears resume & completes
    await user.click(screen.getByRole("button", { name: "Back" }));
    expect(
      screen.getByRole("heading", { name: "Try your dictation" }),
    ).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Skip" }));
    await user.click(screen.getByRole("button", { name: "Start using" }));

    expect(tauri.updateSetting).toHaveBeenCalledWith(
      "onboarding_resume_step",
      "",
    );
    expect(tauri.updateSetting).toHaveBeenCalledWith(
      "onboarding_completed",
      true,
    );
    expect(onComplete).toHaveBeenCalledOnce();
  });

  it("persists theme and sound_cues immediately on WelcomeStep and idempotently on Start Setup", async () => {
    const user = userEvent.setup();
    render(<OnboardingFlow onComplete={vi.fn()} />);

    const soundSwitch = screen.getByRole("switch", {
      name: "Recording sounds",
    });
    await user.click(soundSwitch);
    expect(tauri.updateSetting).toHaveBeenCalledWith("sound_cues", true);

    await user.click(screen.getByRole("button", { name: "Light" }));
    expect(tauri.updateSetting).toHaveBeenCalledWith("theme", "light");
    vi.clearAllMocks();

    await user.click(screen.getByRole("button", { name: "Start Setup" }));

    expect(tauri.updateSetting).toHaveBeenCalledWith("language", "en");
    expect(tauri.updateSetting).toHaveBeenCalledWith("theme", "light");
    expect(tauri.updateSetting).toHaveBeenCalledWith("sound_cues", true);
    expect(
      screen.getByRole("heading", { name: "Choose a microphone" }),
    ).toBeInTheDocument();
  });

  it("reverts WelcomeStep inline preferences when immediate persistence fails", async () => {
    const user = userEvent.setup();
    render(<OnboardingFlow onComplete={vi.fn()} />);

    vi.mocked(tauri.updateSetting).mockRejectedValueOnce(
      new Error("Write failed"),
    );
    const soundSwitch = screen.getByRole("switch", {
      name: "Recording sounds",
    });
    expect(soundSwitch).toHaveAttribute("aria-checked", "false");
    await user.click(soundSwitch);

    await waitFor(() => {
      expect(soundSwitch).toHaveAttribute("aria-checked", "false");
    });

    vi.mocked(tauri.updateSetting).mockRejectedValueOnce(
      new Error("Theme write failed"),
    );
    const lightBtn = screen.getByRole("button", { name: "Light" });
    await user.click(lightBtn);

    await waitFor(() => {
      expect(lightBtn).toHaveAttribute("aria-pressed", "false");
    });
  });

  it("leaves existing llm_engine untouched when Configure Later is selected on SttSetupStep", async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({
      settings: {
        language: "en",
        onboarding_resume_step: "stt_setup",
        stt_engine: "groq",
        groq_api_key_set: true,
        llm_engine: "anthropic",
        llm_provider: "anthropic",
      },
      loaded: true,
      error: null,
    });

    render(<OnboardingFlow onComplete={vi.fn()} />);

    const laterRadio = screen.getByRole("radio", { name: /Set up later/i });
    await user.click(laterRadio);
    await user.click(screen.getByRole("button", { name: "Save & Continue" }));

    await waitFor(() => {
      expect(screen.getByRole("heading", { name: "Hotkey" })).toBeInTheDocument();
    });
    expect(tauri.updateSetting).not.toHaveBeenCalledWith("llm_engine", "off");
  });

  it("saves Offline Local settings without calling setWhisperCppPaths when managed offline is ready", async () => {
    const user = userEvent.setup();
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
      ],
    });
    useSettingsStore.setState({
      settings: {
        language: "en",
        onboarding_resume_step: "stt_setup",
        stt_engine: "whisper_cpp",
        stt_language: "en",
        whisper_cpp_threads: 4,
      },
      loaded: true,
      error: null,
    });

    render(<OnboardingFlow onComplete={vi.fn()} />);

    expect(await screen.findByText("Base")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Save & Continue" }));

    await waitFor(() => {
      expect(screen.getByRole("heading", { name: "Hotkey" })).toBeInTheDocument();
    });
    expect(tauri.updateSetting).toHaveBeenCalledWith(
      "stt_engine",
      "whisper_cpp",
    );
    expect(tauri.updateSetting).toHaveBeenCalledWith("stt_language", "en");
    expect(tauri.updateSetting).toHaveBeenCalledWith("whisper_cpp_threads", 4);
    expect(tauri.setWhisperCppPaths).not.toHaveBeenCalled();
  });
});
