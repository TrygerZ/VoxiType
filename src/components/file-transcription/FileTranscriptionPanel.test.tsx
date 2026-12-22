import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { getCurrentWebview } from "@tauri-apps/api/webview";

import { FileTranscriptionPanel } from "./FileTranscriptionPanel";
import { formatElapsed } from "./FileQueueItem";
import * as tauri from "../../lib/tauri";
import { useCustomModesStore } from "../../stores/customModesStore";
import { useFileTranscriptionStore, type FileItem } from "../../stores/fileTranscriptionStore";
import { useSettingsStore } from "../../stores/settingsStore";
import { useToastStore } from "../../stores/toastStore";

const MEETING = "C:\\audio\\meeting.mp3";
const LECTURE = "C:\\audio\\lecture.wav";

const item = (path: string, patch: Partial<FileItem> = {}): FileItem => ({
  path,
  status: "queued",
  progress: null,
  result: null,
  error: null,
  startedAt: null,
  finishedAt: null,
  ...patch,
});

const done = (path: string, text: string, startedAt: number, finishedAt: number) =>
  item(path, {
    status: "done",
    startedAt,
    finishedAt,
    result: { id: path, text, word_count: 2, duration_ms: 1000, stt_issue: null, llm_issue: null },
  });

describe("FileTranscriptionPanel", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useCustomModesStore.getState().reset();
    useToastStore.setState({ toasts: [] });
    useSettingsStore.setState({ settings: { groq_api_key_set: true, llm_engine: "groq" } });
    useFileTranscriptionStore.setState({
      items: [item(MEETING)],
      options: null,
      picking: false,
      status: "idle",
      cancelled: false,
      exportFormat: "txt",
      exportIncludeTimestamps: false,
      exporting: false,
    });
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("shows the unified LLM engine picker only while cleanup is enabled", () => {
    render(<FileTranscriptionPanel />);
    expect(screen.queryByLabelText("LLM engine")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("switch", { name: "Clean up with LLM" }));

    const engine = screen.getByLabelText("LLM engine") as HTMLSelectElement;
    expect(engine).toHaveValue("openai_compatible");
    expect(engine).toBeEnabled();
    const values = Array.from(engine.options).map((o) => o.value);
    expect(values).toEqual(["openai_compatible", "anthropic", "rule_based"]);
  });

  it("exposes all 6 STT engines and 30-language LanguageSelect", () => {
    render(<FileTranscriptionPanel />);

    const sttSelect = screen.getByLabelText("Transcription engine") as HTMLSelectElement;
    expect(Array.from(sttSelect.options).map((o) => o.value)).toEqual([
      "groq",
      "elevenlabs",
      "deepgram",
      "openai",
      "custom_openai",
      "whisper_cpp",
    ]);

    const langCombo = screen.getByRole("combobox", { name: "Audio language" });
    fireEvent.click(langCombo);
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "ja" } });
    fireEvent.mouseDown(screen.getByRole("option", { name: /Japanese/i }));

    expect(useFileTranscriptionStore.getState().options?.language).toBe("ja");
  });

  it("validates STT and unified LLM setup guards including key reuse and local presets", () => {
    useSettingsStore.setState({
      settings: {
        stt_engine: "elevenlabs",
        elevenlabs_api_key_set: false,
      },
    });
    const { rerender } = render(<FileTranscriptionPanel />);

    expect(screen.getByRole("alert")).toHaveTextContent("ElevenLabs");
    expect(screen.getByRole("button", { name: /Start/ })).toBeDisabled();

    // Custom OpenAI requires valid Base URL
    fireEvent.change(screen.getByLabelText("Transcription engine"), {
      target: { value: "custom_openai" },
    });
    expect(screen.getByRole("alert")).toHaveTextContent("Base URL");
    expect(screen.getByRole("button", { name: /Start/ })).toBeDisabled();

    // Local loopback Custom OpenAI does not require an API key
    act(() => {
      useSettingsStore.setState({
        settings: {
          stt_engine: "custom_openai",
          custom_stt_base_url: "http://localhost:8000/v1",
        },
      });
    });
    rerender(<FileTranscriptionPanel />);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Start/ })).toBeEnabled();

    // whisper_cpp requires both binary and model paths
    fireEvent.change(screen.getByLabelText("Transcription engine"), {
      target: { value: "whisper_cpp" },
    });
    act(() => {
      useSettingsStore.setState({
        settings: {
          whisper_cpp_model_path: "C:\\models\\ggml-base.bin",
        },
      });
    });
    rerender(<FileTranscriptionPanel />);
    expect(screen.getByRole("alert")).toHaveTextContent("whisper.cpp");
    expect(screen.getByRole("button", { name: /Start/ })).toBeDisabled();

    act(() => {
      useSettingsStore.setState({
        settings: {
          whisper_cpp_binary_path: "C:\\whisper\\whisper-cli.exe",
          whisper_cpp_model_path: "C:\\models\\ggml-base.bin",
          llm_provider: "local_ollama",
          llm_base_url: "http://localhost:11434/v1",
        },
      });
    });
    rerender(<FileTranscriptionPanel />);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();

    // Enable LLM cleanup with local_ollama -> no API key needed
    fireEvent.click(screen.getByRole("switch", { name: "Clean up with LLM" }));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Start/ })).toBeEnabled();

    // Switch LLM to Anthropic without key -> blocked
    fireEvent.change(screen.getByLabelText("LLM engine"), {
      target: { value: "anthropic" },
    });
    expect(screen.getByRole("alert")).toHaveTextContent("Anthropic Claude");
    expect(screen.getByRole("button", { name: /Start/ })).toBeDisabled();

    // Switch LLM back to OpenAI-Compatible with Groq preset and reuse_stt_key=false -> requires groq_llm_api_key_set
    fireEvent.change(screen.getByLabelText("LLM engine"), {
      target: { value: "openai_compatible" },
    });
    act(() => {
      useSettingsStore.setState({
        settings: {
          whisper_cpp_binary_path: "C:\\whisper\\whisper-cli.exe",
          whisper_cpp_model_path: "C:\\models\\ggml-base.bin",
          groq_api_key_set: true,
          llm_provider: "groq",
          llm_reuse_stt_key: false,
          groq_llm_api_key_set: false,
        },
      });
    });
    rerender(<FileTranscriptionPanel />);
    expect(screen.getByRole("alert")).toHaveTextContent("Groq");
    expect(screen.getByRole("button", { name: /Start/ })).toBeDisabled();

    // Enable reuse_stt_key -> uses groq_api_key_set and unlocks Start
    act(() => {
      useSettingsStore.setState({
        settings: {
          whisper_cpp_binary_path: "C:\\whisper\\whisper-cli.exe",
          whisper_cpp_model_path: "C:\\models\\ggml-base.bin",
          groq_api_key_set: true,
          llm_provider: "groq",
          llm_reuse_stt_key: true,
        },
      });
    });
    rerender(<FileTranscriptionPanel />);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Start/ })).toBeEnabled();
  });

  it("blocks starting when the chosen engine is not set up", () => {
    useSettingsStore.setState({ settings: { groq_api_key_set: false } });
    render(<FileTranscriptionPanel />);

    expect(screen.getByRole("alert")).toHaveTextContent("API key");
    expect(screen.getByRole("button", { name: /Start/ })).toBeDisabled();
  });

  it("lists every queued file, shows folder path, and exports only finished ones", () => {
    useFileTranscriptionStore.setState({
      items: [done(MEETING, "halo dunia", 0, 65_000), item(LECTURE)],
    });
    render(<FileTranscriptionPanel />);

    expect(screen.getByText("2 / 20 files")).toBeInTheDocument();
    expect(screen.getByText("meeting.mp3")).toBeInTheDocument();
    expect(screen.getByText("lecture.wav")).toBeInTheDocument();
    expect(screen.getByText("C:\\audio")).toBeInTheDocument();
    expect(screen.getByText(/01:05/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Export meeting.mp3" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Export lecture.wav" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Export all \(1\)/ })).toBeEnabled();
  });

  it("ticks the timer of the running file and locks queue mutations", () => {
    vi.useFakeTimers();
    vi.setSystemTime(10_000);
    useFileTranscriptionStore.setState({
      items: [item(MEETING, { status: "running", startedAt: 10_000 })],
      status: "running",
    });
    render(<FileTranscriptionPanel />);
    expect(screen.getByText("00:00")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Cancel batch" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Clear" })).not.toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(3_000);
    });

    expect(screen.getByText("00:03")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Remove meeting.mp3" })).not.toBeInTheDocument();
  });

  it("supports + Add files... and Clear when queue has items", async () => {
    vi.mocked(tauri.pickAudioFiles).mockResolvedValueOnce([LECTURE]);
    render(<FileTranscriptionPanel />);

    fireEvent.click(screen.getByRole("button", { name: "+ Add files..." }));
    await waitFor(() => {
      expect(useFileTranscriptionStore.getState().items).toHaveLength(2);
    });

    fireEvent.click(screen.getByRole("button", { name: "Clear" }));
    expect(useFileTranscriptionStore.getState().items).toHaveLength(0);
  });

  it("highlights dropzone on hover and registers dropped audio paths via Tauri webview event", async () => {
    let handler: ((event: { payload: { type: string; paths?: string[] } }) => void) | undefined;
    const webview = getCurrentWebview();
    vi.mocked(webview.onDragDropEvent).mockImplementation(async (cb) => {
      handler = cb as typeof handler;
      return () => undefined;
    });
    vi.mocked(tauri.registerDroppedAudioFiles).mockResolvedValueOnce([LECTURE]);

    useFileTranscriptionStore.setState({ items: [] });
    render(<FileTranscriptionPanel />);

    await waitFor(() => {
      expect(handler).toBeDefined();
    });

    const dropzone = screen.getByTestId("file-dropzone");
    act(() => {
      handler?.({ payload: { type: "enter", paths: [LECTURE] } });
    });
    expect(dropzone.className).toContain("border-vx-accent-ember");

    await act(async () => {
      handler?.({ payload: { type: "drop", paths: [LECTURE] } });
    });
    expect(tauri.registerDroppedAudioFiles).toHaveBeenCalledWith([LECTURE]);
    await waitFor(() => {
      expect(useFileTranscriptionStore.getState().items.map((i) => i.path)).toContain(LECTURE);
    });
  });

  it("renders Partial STT badge, warning banner, and Retry button for partial transcripts", () => {
    useFileTranscriptionStore.setState({
      items: [
        item(MEETING, {
          status: "done",
          result: {
            id: "partial-1",
            text: "Preserved partial text",
            word_count: 3,
            duration_ms: 4000,
            stt_issue: { count: 1, total: 2, reason: "corrupt AAC frame" },
            llm_issue: null,
          },
        }),
      ],
    });
    const retrySpy = vi.fn().mockResolvedValue(undefined);
    useFileTranscriptionStore.setState({ retry: retrySpy });

    render(<FileTranscriptionPanel />);

    expect(screen.getByText("Partial STT")).toBeInTheDocument();
    const banner = screen.getByRole("alert");
    expect(banner.className).toContain("bg-vx-semantic-warning-soft");

    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(retrySpy).toHaveBeenCalledWith(MEETING);
  });

  it("fires a success toast with destination folder after batch export", async () => {
    useFileTranscriptionStore.setState({
      items: [done(MEETING, "halo dunia", 0, 5000)],
    });
    vi.mocked(tauri.pickExportDirectory).mockResolvedValueOnce("D:\\Exports");
    vi.mocked(tauri.exportTranscripts).mockResolvedValueOnce(["D:\\Exports\\meeting.txt"]);

    render(<FileTranscriptionPanel />);
    fireEvent.click(screen.getByRole("button", { name: /Export all \(1\)/ }));

    await waitFor(() => {
      const toasts = useToastStore.getState().toasts;
      expect(toasts).toHaveLength(1);
      expect(toasts[0].type).toBe("success");
      expect(toasts[0].message).toContain("1");
      expect(toasts[0].description).toBe("D:\\Exports");
    });
  });

  it("formats elapsed time with hours only when needed", () => {
    expect(formatElapsed(59_999)).toBe("00:59");
    expect(formatElapsed(3_600_000 + 61_000)).toBe("1:01:01");
  });

  it("expands a single completed file by default and toggles collapsed/expanded", () => {
    useFileTranscriptionStore.setState({
      items: [done(MEETING, "Single transcript body", 0, 5000)],
    });

    render(<FileTranscriptionPanel />);

    const toggle = screen.getByRole("button", { name: "Hide result of meeting.mp3" });
    expect(toggle).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByText("Single transcript body")).toBeInTheDocument();

    fireEvent.click(toggle);
    expect(screen.queryByText("Single transcript body")).not.toBeInTheDocument();

    const expandToggle = screen.getByRole("button", { name: "Show result of meeting.mp3" });
    expect(expandToggle).toHaveAttribute("aria-expanded", "false");

    fireEvent.click(expandToggle);
    expect(screen.getByText("Single transcript body")).toBeInTheDocument();
  });

  it("collapses completed files by default in a multi-file batch and expands on toggle", () => {
    useFileTranscriptionStore.setState({
      items: [
        done(MEETING, "First batch transcript", 0, 5000),
        done(LECTURE, "Second batch transcript", 0, 6000),
      ],
    });

    render(<FileTranscriptionPanel />);

    expect(screen.queryByText("First batch transcript")).not.toBeInTheDocument();
    expect(screen.queryByText("Second batch transcript")).not.toBeInTheDocument();

    const toggleFirst = screen.getByRole("button", { name: "Show result of meeting.mp3" });
    expect(toggleFirst).toHaveAttribute("aria-expanded", "false");

    fireEvent.click(toggleFirst);
    expect(screen.getByText("First batch transcript")).toBeInTheDocument();
    expect(screen.queryByText("Second batch transcript")).not.toBeInTheDocument();
  });

  it("applies defaultOpen and collapsible toggle to partial-issue completed cards", () => {
    useFileTranscriptionStore.setState({
      items: [
        item(MEETING, {
          status: "done",
          result: {
            id: "partial-batch-1",
            text: "Partial batch text",
            word_count: 3,
            duration_ms: 4000,
            stt_issue: { count: 1, total: 2, reason: "corrupt frame" },
            llm_issue: null,
          },
        }),
        item(LECTURE),
      ],
    });

    render(<FileTranscriptionPanel />);

    expect(screen.getByText("Partial STT")).toBeInTheDocument();
    expect(screen.queryByText("Partial batch text")).not.toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();

    const toggle = screen.getByRole("button", { name: "Show result of meeting.mp3" });
    expect(toggle).toHaveAttribute("aria-expanded", "false");

    fireEvent.click(toggle);
    expect(screen.getByText("Partial batch text")).toBeInTheDocument();
    expect(screen.getByRole("alert")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Hide result of meeting.mp3" }));
    expect(screen.queryByText("Partial batch text")).not.toBeInTheDocument();
  });

  it("checks Groq fallback key when global llm_provider is anthropic and file LLM overrides to openai_compatible", () => {
    useSettingsStore.setState({
      settings: {
        stt_engine: "groq",
        groq_api_key_set: false,
        deepgram_api_key_set: true,
        llm_engine: "anthropic",
        llm_provider: "anthropic",
        llm_base_url: "",
        anthropic_api_key_set: true,
      },
      loaded: true,
    });
    useFileTranscriptionStore.setState({
      items: [item(MEETING)],
      options: {
        stt_engine: "deepgram",
        language: "auto",
        llm_engine: "openai_compatible",
        apply_dictionary: true,
      },
    });

    render(<FileTranscriptionPanel />);

    // Must not falsely treat Anthropic's key as satisfying OpenAI-compatible (Groq fallback).
    expect(screen.getByRole("alert")).toHaveTextContent("Groq");
    expect(screen.getByRole("button", { name: /Start/ })).toBeDisabled();
  });

  it("allows keyless remote HTTPS custom_openai STT matching backend contract", () => {
    useSettingsStore.setState({
      settings: {
        stt_engine: "custom_openai",
        custom_stt_base_url: "https://whisper.internal.example/v1",
        custom_stt_api_key_set: false,
      },
      loaded: true,
    });
    useFileTranscriptionStore.setState({
      items: [item(MEETING)],
      options: {
        stt_engine: "custom_openai",
        language: "auto",
        llm_engine: null,
        apply_dictionary: false,
      },
    });

    render(<FileTranscriptionPanel />);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Start/ })).toBeEnabled();
  });

  it("shows Mode select with custom modes when LLM is enabled, clamps deleted mode, and coerces active_mode file", async () => {
    const meetingMode = {
      id: "m-1",
      name: "Meeting Notes",
      prompt: "Summarize decisions.",
      icon: "file-text",
      default_language: null,
      sort_order: 0,
      created_at: "2026-01-01T00:00:00Z",
      updated_at: "2026-01-01T00:00:00Z",
    };
    vi.mocked(tauri.getCustomModes).mockResolvedValueOnce([meetingMode]);
    useSettingsStore.setState({
      settings: { groq_api_key_set: true, llm_engine: "groq", active_mode: "file" },
    });

    render(<FileTranscriptionPanel />);

    expect(useFileTranscriptionStore.getState().options?.mode).toBe("dictation");
    expect(screen.queryByLabelText("Formatting mode")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("switch", { name: "Clean up with LLM" }));

    const modeSelect = (await screen.findByLabelText("Formatting mode")) as HTMLSelectElement;
    await waitFor(() => {
      expect(Array.from(modeSelect.options).map((o) => o.value)).toEqual([
        "dictation",
        "message",
        "email",
        "custom:m-1",
      ]);
    });

    fireEvent.change(modeSelect, { target: { value: "custom:m-1" } });
    expect(useFileTranscriptionStore.getState().options?.mode).toBe("custom:m-1");

    act(() => {
      useCustomModesStore.setState({ modes: [], loaded: true, loading: false });
    });
    expect(modeSelect).toHaveValue("dictation");
  });

  it("toggles Include timestamps option switch", () => {
    render(<FileTranscriptionPanel />);

    const tsSwitch = screen.getByRole("switch", { name: "Include timestamps" });
    expect(tsSwitch).toHaveAttribute("aria-checked", "false");

    fireEvent.click(tsSwitch);
    expect(tsSwitch).toHaveAttribute("aria-checked", "true");
    expect(useFileTranscriptionStore.getState().options?.include_timestamps).toBe(true);
  });

  it("exposes all 7 export formats in 2 optgroups and toggles timestamp export option and helper note", () => {
    const segments = [{ start_ms: 0, end_ms: 3000, text: "Opening line." }];
    useFileTranscriptionStore.setState({
      items: [
        item(MEETING, {
          status: "done",
          result: {
            id: "seg-1",
            text: "Opening line.",
            word_count: 2,
            duration_ms: 3000,
            segments,
            stt_issue: null,
            llm_issue: null,
          },
        }),
      ],
    });

    render(<FileTranscriptionPanel />);

    const exportSelect = screen.getByLabelText("Export format") as HTMLSelectElement;
    const groups = Array.from(exportSelect.querySelectorAll("optgroup"));
    expect(groups.map((g) => g.label)).toEqual(["Documents", "Subtitles & Data"]);
    expect(Array.from(groups[0].querySelectorAll("option")).map((o) => o.value)).toEqual([
      "txt",
      "docx",
      "pdf",
      "md",
    ]);
    expect(Array.from(groups[1].querySelectorAll("option")).map((o) => o.value)).toEqual([
      "srt",
      "vtt",
      "json",
    ]);

    const includeTsSwitch = screen.getByRole("switch", {
      name: "Include [MM:SS] timestamps",
    });
    fireEvent.click(includeTsSwitch);
    expect(useFileTranscriptionStore.getState().exportIncludeTimestamps).toBe(true);

    fireEvent.change(exportSelect, { target: { value: "md" } });
    expect(
      screen.queryByRole("switch", { name: "Include [MM:SS] timestamps" }),
    ).not.toBeInTheDocument();

    fireEvent.change(exportSelect, { target: { value: "srt" } });
    expect(screen.queryByRole("status")).not.toBeInTheDocument();

    act(() => {
      useFileTranscriptionStore.setState({
        items: [done(MEETING, "No segments here", 0, 2000)],
      });
    });
    expect(screen.getByRole("status")).toHaveTextContent(
      "Segments unavailable - single-cue fallback will be exported",
    );

    fireEvent.change(exportSelect, { target: { value: "pdf" } });
    expect(
      screen.queryByRole("switch", { name: "Include [MM:SS] timestamps" }),
    ).not.toBeInTheDocument();
  });

  it("switches TranscriptView tabs in FileQueueItem and copies tab-aware text for clean and partial results", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    const originalClipboard = window.navigator.clipboard;
    Object.defineProperty(window.navigator, "clipboard", {
      value: { writeText },
      configurable: true,
    });
    const segments = [
      { start_ms: 0, end_ms: 12000, text: "Welcome everyone." },
      { start_ms: 75000, end_ms: 80000, text: "Review metrics." },
    ];
    useFileTranscriptionStore.setState({
      items: [
        item(MEETING, {
          status: "done",
          result: {
            id: "clean-ts",
            text: "Welcome everyone. Review metrics.",
            word_count: 4,
            duration_ms: 80000,
            segments,
            stt_issue: null,
            llm_issue: null,
          },
        }),
      ],
    });

    try {
      const { rerender } = render(<FileTranscriptionPanel />);

      fireEvent.click(screen.getByRole("tab", { name: "Timestamps" }));
      expect(screen.getByText("00:00")).toBeInTheDocument();
      expect(screen.getByText("01:15")).toBeInTheDocument();

      fireEvent.click(screen.getByRole("button", { name: "Copy" }));
      await waitFor(() => {
        expect(writeText).toHaveBeenCalledWith(
          "[00:00] Welcome everyone.\n[01:15] Review metrics.",
        );
      });

      act(() => {
        useFileTranscriptionStore.setState({
          items: [
            item(MEETING, {
              status: "done",
              result: {
                id: "partial-ts",
                text: "Welcome everyone. Review metrics.",
                word_count: 4,
                duration_ms: 80000,
                segments,
                stt_issue: null,
                llm_issue: { count: 1, total: 2, reason: "timeout" },
              },
            }),
          ],
        });
      });
      rerender(<FileTranscriptionPanel />);

      expect(screen.getByText("Partial LLM")).toBeInTheDocument();
      expect(screen.getByText("1 of 2 segments kept as raw text")).toBeInTheDocument();
      fireEvent.click(screen.getByRole("button", { name: /^(Copy|Copied)$/ }));
      await waitFor(() => {
        expect(writeText).toHaveBeenCalledTimes(2);
        expect(writeText).toHaveBeenLastCalledWith(
          "[00:00] Welcome everyone.\n[01:15] Review metrics.",
        );
      });
    } finally {
      Object.defineProperty(window.navigator, "clipboard", {
        value: originalClipboard,
        configurable: true,
      });
    }
  });

  it("enables Start for managed_server whisper_cpp when server paths are set and blocks when missing", () => {
    useSettingsStore.setState({
      settings: {
        stt_engine: "whisper_cpp",
        whisper_cpp_mode: "managed_server",
        whisper_server_binary_path: "C:\\data\\offline\\whisper-server.exe",
        whisper_server_model_path: "C:\\data\\offline\\ggml-base.bin",
      },
      loaded: true,
    });
    useFileTranscriptionStore.setState({
      items: [item(MEETING)],
      options: {
        stt_engine: "whisper_cpp",
        language: "auto",
        llm_engine: null,
        apply_dictionary: false,
      },
    });

    const { rerender } = render(<FileTranscriptionPanel />);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Start/ })).toBeEnabled();

    act(() => {
      useSettingsStore.setState({
        settings: {
          stt_engine: "whisper_cpp",
          whisper_cpp_mode: "managed_server",
          whisper_server_binary_path: "C:\\data\\offline\\whisper-server.exe",
          whisper_server_model_path: "",
        },
        loaded: true,
      });
    });
    rerender(<FileTranscriptionPanel />);
    expect(screen.getByRole("alert")).toHaveTextContent("whisper.cpp");
    expect(screen.getByRole("button", { name: /Start/ })).toBeDisabled();
  });
});
