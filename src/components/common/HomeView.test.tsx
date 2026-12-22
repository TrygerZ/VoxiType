import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { HomeView } from "./HomeView";
import * as tauri from "../../lib/tauri";
import { setNavigator } from "../../lib/navigate";
import { useAppStore } from "../../stores/appStore";
import { useCustomModesStore } from "../../stores/customModesStore";
import { useDictionaryStore } from "../../stores/dictionaryStore";
import { useHistoryStore } from "../../stores/historyStore";
import { useSettingsStore } from "../../stores/settingsStore";
import { useSnippetStore } from "../../stores/snippetStore";
import { useStatsStore } from "../../stores/statsStore";
import { useToastStore } from "../../stores/toastStore";

describe("HomeView recording actions", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useToastStore.setState({ toasts: [] });
    useAppStore.setState({
      state: "idle",
      durationSec: 0,
      wordCount: null,
      errorMessage: null,
    });
    useSettingsStore.setState({
      settings: { language: "en" },
      loaded: true,
      error: null,
    });
    useHistoryStore.setState({
      items: [],
      loading: false,
      error: null,
      query: "",
    });
    useDictionaryStore.setState({ entries: [], loading: false, error: null });
    useSnippetStore.setState({ snippets: [], loading: false, error: null });
    useCustomModesStore.getState().reset();
    vi.mocked(tauri.getCustomModes).mockResolvedValue([]);
    useStatsStore.setState({
      totals: { total_words: 0, total_duration_ms: 0, total_sessions: 0 },
      loaded: false,
      error: null,
    });
  });

  it("supports all 30 languages in the translation target LanguageSelect without Auto", async () => {
    const settings = {
      language: "en",
      translation_enabled: true,
      translation_target: "en",
    };
    vi.mocked(tauri.getSettings).mockResolvedValueOnce(settings);
    useSettingsStore.setState({
      settings,
      loaded: true,
      error: null,
    });

    render(<HomeView />);
    const user = userEvent.setup();

    const targetCombo = screen.getByRole("combobox", { name: "Target language" });
    await user.click(targetCombo);

    expect(screen.queryByRole("option", { name: /Auto-detect/i })).not.toBeInTheDocument();
    expect(screen.getByRole("option", { name: /English/i })).toBeInTheDocument();
    expect(
      screen.getByRole("option", { name: /Indonesian \(Bahasa Indonesia\)/i }),
    ).toBeInTheDocument();

    const search = screen.getByRole("textbox");
    await user.type(search, "Japanese");
    await user.click(screen.getByRole("option", { name: /Japanese/i }));

    expect(tauri.updateSetting).toHaveBeenCalledWith("translation_target", "ja");
  });

  it("surfaces start recording failure as toast", async () => {
    vi.mocked(tauri.startRecording).mockRejectedValueOnce(
      new Error("microphone permission denied"),
    );

    render(<HomeView />);

    const user = userEvent.setup();
    const micButton = screen.getByTitle(/start dictat|mulai mendikte/i);

    await user.click(micButton);

    await waitFor(() => {
      const toasts = useToastStore.getState().toasts;
      expect(toasts.length).toBe(1);
      expect(toasts[0].message).toBe("microphone permission denied");
      expect(toasts[0].type).toBe("error");
    });
  });

  it("surfaces stop recording failure as toast", async () => {
    useAppStore.setState({ state: "recording" });
    vi.mocked(tauri.stopRecording).mockRejectedValueOnce(
      new Error("failed to stop pipeline"),
    );

    render(<HomeView />);

    const user = userEvent.setup();
    const micButton = screen.getByTitle(/stop dictat|selesai mendikte/i);

    await user.click(micButton);

    await waitFor(() => {
      const toasts = useToastStore.getState().toasts;
      expect(toasts.length).toBe(1);
      expect(toasts[0].message).toBe("failed to stop pipeline");
      expect(toasts[0].type).toBe("error");
    });
  });

  it("names the injection target after a session reaches the app", () => {
    useAppStore.setState({
      wordCount: 4,
      outcome: { injected: true, appContext: "winword" },
    });

    render(<HomeView />);

    expect(screen.getByText("Inserted into winword")).toHaveAttribute(
      "role",
      "status",
    );
  });

  it("says the text stayed in History when injection failed", () => {
    useAppStore.setState({
      wordCount: 4,
      outcome: { injected: false, appContext: "winword" },
    });

    render(<HomeView />);

    expect(
      screen.getByText("The text did not reach the target app. It is saved in History."),
    ).toHaveAttribute("role", "status");
  });

  it("avoids duplicate recording invocations on rapid toggles", async () => {
    let resolveFirst!: () => void;
    const pendingPromise = new Promise<void>((resolve) => {
      resolveFirst = resolve;
    });

    vi.mocked(tauri.startRecording).mockImplementationOnce(() => pendingPromise);

    render(<HomeView />);

    const user = userEvent.setup();
    const micButton = screen.getByTitle(/start dictat|mulai mendikte/i);

    await user.click(micButton);
    await user.click(micButton);
    await user.click(micButton);

    expect(tauri.startRecording).toHaveBeenCalledTimes(1);

    resolveFirst();
  });
});

describe("HomeView v2 redesign & navigation", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    setNavigator(null);
    useCustomModesStore.getState().reset();
    vi.mocked(tauri.getCustomModes).mockResolvedValue([]);
    useToastStore.setState({ toasts: [] });
    useAppStore.setState({
      state: "idle",
      durationSec: 0,
      wordCount: null,
      outcome: null,
      errorMessage: null,
    });
    useSettingsStore.setState({
      settings: {
        language: "en",
        groq_api_key_set: true,
        mic_device: "Shure MV7 (USB Audio)",
        stt_engine: "groq",
        llm_engine: "groq",
        stt_language: "auto",
        active_mode: "dictation",
        hotkey: { key: "Ctrl+Space", mode: "ptt" },
      },
      loaded: true,
      error: null,
    });
    useDictionaryStore.setState({
      entries: [
        {
          id: "d1",
          word: "VoxiType",
          pronunciation: null,
          category: "custom",
          replacement: null,
          language: "en",
          usage_count: 3,
          is_active: true,
        },
        {
          id: "d2",
          word: "Tauri",
          pronunciation: null,
          category: "custom",
          replacement: null,
          language: "en",
          usage_count: 1,
          is_active: false,
        },
      ],
      loading: false,
      error: null,
    });
    useSnippetStore.setState({
      snippets: [
        {
          id: "s1",
          name: "signoff",
          trigger_phrase: "sign off",
          content: "Best regards,",
          category: null,
          mode: null,
          usage_count: 2,
          is_active: true,
        },
      ],
      loading: false,
      error: null,
    });
    useStatsStore.setState({
      totals: { total_words: 28600, total_duration_ms: 12_240_000, total_sessions: 312 },
      loaded: true,
      error: null,
    });
    useHistoryStore.setState({
      items: [
        {
          id: "rec-1",
          text_raw: "Let us align on the API schema",
          text_formatted: "Let's align on the API schema before Friday.",
          mode: "message",
          source_lang: "en",
          duration_ms: 6000,
          word_count: 8,
          character_count: 44,
          stt_engine: "groq",
          llm_engine: "groq",
          app_context: "Slack",
          created_at: new Date().toISOString(),
          is_pinned: false,
        },
      ],
      loading: false,
      error: null,
      query: "",
    });
  });

  it("navigates to Settings Audio, Settings STT, Dictionary, Snippets, and History from quick links", async () => {
    const navSpy = vi.fn();
    setNavigator(navSpy);

    render(<HomeView />);
    const user = userEvent.setup();

    await user.click(screen.getByRole("button", { name: /Shure MV7/i }));
    expect(navSpy).toHaveBeenCalledWith("settings", "audio");

    await user.click(screen.getByRole("button", { name: /Groq Whisper/i }));
    expect(navSpy).toHaveBeenCalledWith("settings", "stt");

    await user.click(screen.getByRole("button", { name: /terms/i }));
    expect(navSpy).toHaveBeenCalledWith("dictionary", undefined);

    await user.click(screen.getByRole("button", { name: /snippets/i }));
    expect(navSpy).toHaveBeenCalledWith("snippets", undefined);

    await user.click(screen.getByRole("button", { name: /View all in History/i }));
    expect(navSpy).toHaveBeenCalledWith("history", undefined);
  });

  it("updates stt_language via the Active Setup 30-language LanguageSelect", async () => {
    render(<HomeView />);
    const user = userEvent.setup();

    const langCombo = screen.getByRole("combobox", { name: "Language" });
    expect(langCombo).toHaveTextContent("Auto-detect");

    await user.click(langCombo);
    const search = screen.getByRole("textbox");
    await user.type(search, "Japanese");
    await user.click(screen.getByRole("option", { name: /Japanese/i }));

    expect(tauri.updateSetting).toHaveBeenCalledWith("stt_language", "ja");
  });

  it("displays accurate Speech & LLM summary for all 6 STT engines and unified LLM engines", () => {
    const cases: Array<{
      settings: Record<string, unknown>;
      expected: string;
    }> = [
      {
        settings: {
          stt_engine: "elevenlabs",
          elevenlabs_api_key_set: true,
          llm_engine: "anthropic",
        },
        expected: "ElevenLabs · Claude",
      },
      {
        settings: {
          stt_engine: "deepgram",
          deepgram_api_key_set: true,
          llm_engine: "openai_compatible",
          llm_provider: "local_ollama",
        },
        expected: "Deepgram · Ollama (Local)",
      },
      {
        settings: {
          stt_engine: "openai",
          openai_api_key_set: true,
          llm_engine: "openai_compatible",
          llm_provider: "gemini",
        },
        expected: "OpenAI STT · Google Gemini",
      },
      {
        settings: {
          stt_engine: "custom_openai",
          custom_stt_base_url: "http://localhost:8000/v1",
          llm_engine: "rule_based",
        },
        expected: "Custom STT · Rule-based",
      },
      {
        settings: {
          stt_engine: "whisper_cpp",
          whisper_cpp_binary_path: "C:\\whisper\\whisper-cli.exe",
          whisper_cpp_model_path: "C:\\models\\ggml-base.bin",
          llm_engine: "off",
        },
        expected: "whisper.cpp · Raw",
      },
    ];

    const { rerender } = render(<HomeView />);
    for (const tc of cases) {
      useSettingsStore.setState({
        settings: { language: "en", ...tc.settings },
        loaded: true,
        error: null,
      });
      rerender(<HomeView />);
      expect(screen.getByText(new RegExp(tc.expected.replace(/[()]/g, "\\$&")))).toBeInTheDocument();
      expect(screen.queryByText("No transcription engine configured")).not.toBeInTheDocument();
    }
  });

  it("renders Copy and Pin icon buttons for recent items and omits banned glass classes", async () => {
    const entry = {
      id: "rec-1",
      text_raw: "Let us align on the API schema",
      text_formatted: "Let's align on the API schema before Friday.",
      mode: "message",
      source_lang: "en",
      duration_ms: 6000,
      word_count: 8,
      character_count: 44,
      stt_engine: "groq",
      llm_engine: "groq",
      app_context: "Slack",
      created_at: new Date().toISOString(),
      is_pinned: false,
    };
    vi.mocked(tauri.getHistory).mockResolvedValueOnce([entry]);
    useHistoryStore.setState({ items: [entry] });

    const { container } = render(<HomeView />);
    const user = userEvent.setup();
    const writeText = vi
      .spyOn(window.navigator.clipboard, "writeText")
      .mockResolvedValue(undefined);

    expect(container.querySelector(".backdrop-blur-md")).toBeNull();
    expect(container.querySelector(".rounded-3xl")).toBeNull();
    expect(container.querySelector(".blur-3xl")).toBeNull();
    expect(container.querySelector('img[src="/logo.png"]')).not.toBeNull();

    await user.click(screen.getByRole("button", { name: /^Copy$/i }));
    expect(writeText).toHaveBeenCalledWith(
      "Let's align on the API schema before Friday.",
    );

    await user.click(screen.getByRole("button", { name: /Pin transcription/i }));
    expect(tauri.pinHistory).toHaveBeenCalledWith("rec-1", true);
  });

  it("shows recording timer, Stop morph, and vx-mic-pulse ripples when recording is active", () => {
    useAppStore.setState({ state: "recording", durationSec: 14 });

    const { container } = render(<HomeView />);

    expect(screen.getByText("00:14")).toBeInTheDocument();
    expect(screen.getByText("Recording · 00:14")).toBeInTheDocument();
    expect(screen.getByTestId("mic-stop-icon")).toBeInTheDocument();
    expect(container.querySelectorAll(".vx-mic-pulse")).toHaveLength(2);
  });

  it("renders calibrated WpmHalfRing with computed WPM and sliding mode pill", () => {
    render(<HomeView />);

    const ring = screen.getByTestId("wpm-half-ring");
    expect(ring).toBeInTheDocument();
    expect(ring).toHaveTextContent("80");
    expect(ring).toHaveTextContent("WPM");
    expect(screen.getByText("Speaking pace")).toBeInTheDocument();
    expect(screen.getByTestId("mode-active-pill")).toBeInTheDocument();
  });

  it("shows orbiting hairline ring while processing and brief success flash on completion", () => {
    useAppStore.setState({ state: "processing" });
    const { rerender } = render(<HomeView />);

    const orbit = screen.getByTestId("mic-orbit-ring");
    expect(orbit.getAttribute("class")).toContain("vx-mic-orbit");

    useAppStore.setState({
      state: "idle",
      wordCount: 12,
      outcome: { injected: true, appContext: "Slack" },
    });
    rerender(<HomeView />);

    expect(screen.getByTestId("mic-success-icon")).toBeInTheDocument();
  });

  it("omits file from mode buttons and coerces legacy file active_mode to dictation", () => {
    useSettingsStore.setState({
      settings: {
        language: "en",
        active_mode: "file",
      },
      loaded: true,
      error: null,
    });

    render(<HomeView />);

    const dictationBtn = screen.getByRole("button", { name: /Dictation/i });
    expect(dictationBtn).toHaveAttribute("aria-pressed", "true");
    expect(screen.queryByRole("button", { name: /File Transcription/i })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^File$/i })).not.toBeInTheDocument();
  });

  it("hides the Custom dropdown button when no custom modes exist", () => {
    render(<HomeView />);

    expect(screen.queryByRole("button", { name: /^Custom$/i })).not.toBeInTheDocument();
  });

  it("renders compact Custom dropdown beside 3-col rail, lists modes, and navigates to Manage Modes", async () => {
    const navSpy = vi.fn();
    setNavigator(navSpy);
    const customModes = [
      {
        id: "mode-1",
        name: "Meeting Notes",
        prompt: "Format into meeting notes",
        icon: "file-text",
        default_language: null,
        sort_order: 0,
        created_at: "2026-01-01T00:00:00Z",
        updated_at: "2026-01-01T00:00:00Z",
      },
      {
        id: "mode-2",
        name: "Coding Prompt",
        prompt: "Rewrite as prompt",
        icon: "code",
        default_language: "en",
        sort_order: 1,
        created_at: "2026-01-01T00:00:00Z",
        updated_at: "2026-01-01T00:00:00Z",
      },
    ];
    vi.mocked(tauri.getCustomModes).mockResolvedValue(customModes);
    useCustomModesStore.setState({ modes: customModes, loaded: true, loading: false });

    render(<HomeView />);
    const user = userEvent.setup();

    const trigger = await screen.findByRole("button", { name: /^Custom$/i });
    expect(trigger).toHaveAttribute("aria-haspopup", "menu");
    expect(trigger).toHaveAttribute("aria-expanded", "false");

    await user.click(trigger);
    expect(trigger).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("menu")).toBeInTheDocument();
    expect(screen.getByText("Custom Modes")).toBeInTheDocument();
    expect(screen.getByRole("menuitemradio", { name: "Meeting Notes" })).toHaveAttribute(
      "aria-checked",
      "false",
    );
    expect(screen.getByRole("menuitemradio", { name: "Coding Prompt" })).toHaveAttribute(
      "aria-checked",
      "false",
    );

    await user.click(screen.getByRole("menuitem", { name: /Manage Modes/i }));
    expect(navSpy).toHaveBeenCalledWith("settings", "modes");
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
  });

  it("selects a custom mode via updateSetting, highlights trigger, hides built-in pill, and closes on Escape", async () => {
    const customModes = [
      {
        id: "mode-1",
        name: "Meeting Notes",
        prompt: "Format into meeting notes",
        icon: "file-text",
        default_language: null,
        sort_order: 0,
        created_at: "2026-01-01T00:00:00Z",
        updated_at: "2026-01-01T00:00:00Z",
      },
    ];
    const settings = {
      language: "en",
      groq_api_key_set: true,
      active_mode: "custom:mode-1",
    };
    vi.mocked(tauri.getSettings).mockResolvedValueOnce(settings);
    vi.mocked(tauri.getCustomModes).mockResolvedValue(customModes);
    useCustomModesStore.setState({ modes: customModes, loaded: true, loading: false });
    useSettingsStore.setState({
      settings,
      loaded: true,
      error: null,
    });

    render(<HomeView />);
    const user = userEvent.setup();

    const trigger = await screen.findByRole("button", { name: /Meeting Notes/i });
    expect(trigger.className).toContain("border-vx-accent-ember");
    expect(screen.getByTestId("mode-active-pill").className).toContain("opacity-0");
    expect(screen.getByRole("button", { name: /Dictation/i })).toHaveAttribute(
      "aria-pressed",
      "false",
    );

    await user.click(trigger);
    expect(screen.getByRole("menuitemradio", { name: "Meeting Notes" })).toHaveAttribute(
      "aria-checked",
      "true",
    );
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();

    await user.click(trigger);
    await user.click(screen.getByRole("menuitemradio", { name: "Meeting Notes" }));
    expect(tauri.updateSetting).toHaveBeenCalledWith("active_mode", "custom:mode-1");
  });

  it("resolves custom:<id> mode names in Recent Transcriptions metadata with fallback", () => {
    const customModes = [
      {
        id: "mode-1",
        name: "Meeting Notes",
        prompt: "Format into meeting notes",
        icon: "file-text",
        default_language: null,
        sort_order: 0,
        created_at: "2026-01-01T00:00:00Z",
        updated_at: "2026-01-01T00:00:00Z",
      },
    ];
    vi.mocked(tauri.getCustomModes).mockResolvedValue(customModes);
    useCustomModesStore.setState({ modes: customModes, loaded: true, loading: false });
    useHistoryStore.setState({
      items: [
        {
          id: "rec-custom-1",
          text_raw: "raw meeting",
          text_formatted: "formatted meeting",
          mode: "custom:mode-1",
          source_lang: "en",
          duration_ms: 4000,
          word_count: 2,
          character_count: 17,
          stt_engine: "groq",
          llm_engine: "groq",
          app_context: "Zoom",
          created_at: new Date().toISOString(),
          is_pinned: false,
        },
        {
          id: "rec-custom-deleted",
          text_raw: "raw deleted",
          text_formatted: "formatted deleted",
          mode: "custom:deleted-id",
          source_lang: "en",
          duration_ms: 4000,
          word_count: 2,
          character_count: 17,
          stt_engine: "groq",
          llm_engine: "groq",
          app_context: "Docs",
          created_at: new Date().toISOString(),
          is_pinned: false,
        },
      ],
      loading: false,
      error: null,
      query: "",
    });

    render(<HomeView />);

    expect(screen.getByText(/Meeting Notes · Zoom/i)).toBeInTheDocument();
    expect(screen.getByText(/Custom · Docs/i)).toBeInTheDocument();
  });

  it("treats managed_server whisper_cpp paths as configured and flags missing managed paths", () => {
    useSettingsStore.setState({
      settings: {
        language: "en",
        stt_engine: "whisper_cpp",
        whisper_cpp_mode: "managed_server",
        whisper_server_binary_path: "C:\\data\\offline\\whisper-server.exe",
        whisper_server_model_path: "C:\\data\\offline\\ggml-base.bin",
      },
      loaded: true,
      error: null,
    });

    const { rerender } = render(<HomeView />);
    expect(
      screen.queryByText("No transcription engine configured"),
    ).not.toBeInTheDocument();

    useSettingsStore.setState({
      settings: {
        language: "en",
        stt_engine: "whisper_cpp",
        whisper_cpp_mode: "managed_server",
        whisper_server_binary_path: "C:\\data\\offline\\whisper-server.exe",
        whisper_server_model_path: "",
      },
      loaded: true,
      error: null,
    });
    rerender(<HomeView />);
    expect(
      screen.getByText("No transcription engine configured"),
    ).toBeInTheDocument();
  });
});
