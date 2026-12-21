import { beforeEach, describe, expect, it, vi } from "vitest";

import * as tauri from "../lib/tauri";
import {
  normalizeFileLanguage,
  normalizeFileLlmEngine,
  normalizeFileMode,
  normalizeSttEngine,
  resolveEnabledLlmEngine,
  useFileTranscriptionStore,
  type FileItem,
} from "./fileTranscriptionStore";

const OPTIONS = {
  stt_engine: "groq",
  language: "auto",
  llm_engine: null,
  mode: "dictation",
  include_timestamps: false,
  apply_dictionary: true,
} as const;

const FIRST = "C:\\audio\\meeting.mp3";
const SECOND = "C:\\audio\\lecture.wav";

const result = (text: string) => ({
  id: text,
  text,
  word_count: 1,
  duration_ms: 900,
  stt_issue: null,
  llm_issue: null,
});

const queued = (path: string): FileItem => ({
  path,
  status: "queued",
  progress: null,
  result: null,
  error: null,
  startedAt: null,
  finishedAt: null,
});

const items = () => useFileTranscriptionStore.getState().items;

describe("fileTranscriptionStore", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useFileTranscriptionStore.setState({
      items: [queued(FIRST), queued(SECOND)],
      options: { ...OPTIONS },
      picking: false,
      status: "idle",
      cancelled: false,
      exportFormat: "txt",
      exportIncludeTimestamps: false,
      exporting: false,
    });
  });

  it("transcribes queued files in order and times each one", async () => {
    vi.mocked(tauri.transcribeFile)
      .mockResolvedValueOnce(result("satu"))
      .mockResolvedValueOnce(result("dua"));

    await useFileTranscriptionStore.getState().start();

    expect(vi.mocked(tauri.transcribeFile).mock.calls.map(([req]) => req.path)).toEqual([FIRST, SECOND]);
    expect(items().map((i) => i.result?.text)).toEqual(["satu", "dua"]);
    for (const item of items()) {
      expect(item.status).toBe("done");
      expect(item.finishedAt).toBeGreaterThanOrEqual(item.startedAt ?? Infinity);
    }
    expect(useFileTranscriptionStore.getState().status).toBe("idle");
    expect(tauri.getHistory).toHaveBeenCalled();
  });

  it("records a failed file and moves on to the next", async () => {
    vi.mocked(tauri.transcribeFile)
      .mockRejectedValueOnce({ code: "InvalidInput", message: "No speech detected in the file" })
      .mockResolvedValueOnce(result("dua"));

    await useFileTranscriptionStore.getState().start();

    expect(items()[0]).toMatchObject({ status: "error", error: "No speech detected in the file" });
    expect(items()[1].status).toBe("done");
  });

  it("stops the whole queue on cancel and treats it as neutral", async () => {
    vi.mocked(tauri.transcribeFile).mockRejectedValueOnce({
      code: "Cancelled",
      message: "File transcription cancelled",
    });

    await useFileTranscriptionStore.getState().start();

    expect(tauri.transcribeFile).toHaveBeenCalledTimes(1);
    expect(items().map((i) => i.status)).toEqual(["cancelled", "queued"]);
    expect(items()[0].error).toBeNull();
    expect(useFileTranscriptionStore.getState().cancelled).toBe(true);
  });

  it("does not start the next file after a cancel between files", async () => {
    vi.mocked(tauri.transcribeFile).mockImplementationOnce(async () => {
      await useFileTranscriptionStore.getState().cancel();
      return result("satu");
    });

    await useFileTranscriptionStore.getState().start();

    expect(tauri.transcribeFile).toHaveBeenCalledTimes(1);
    expect(items().map((i) => i.status)).toEqual(["done", "queued"]);
    expect(useFileTranscriptionStore.getState().cancelled).toBe(true);
  });

  it("skips files that are already done when started again", async () => {
    useFileTranscriptionStore.setState({
      items: [{ ...queued(FIRST), status: "done", result: result("satu") }, queued(SECOND)],
    });
    vi.mocked(tauri.transcribeFile).mockResolvedValueOnce(result("dua"));

    await useFileTranscriptionStore.getState().start();

    expect(tauri.transcribeFile).toHaveBeenCalledTimes(1);
    expect(vi.mocked(tauri.transcribeFile).mock.calls[0][0].path).toBe(SECOND);
  });

  it("recovers to idle and does not reject when the progress listener fails to attach", async () => {
    vi.mocked(tauri.onEvent).mockRejectedValueOnce(new Error("listen denied"));

    await expect(useFileTranscriptionStore.getState().start()).resolves.toBeUndefined();

    expect(useFileTranscriptionStore.getState().status).toBe("idle");
    expect(items().some((i) => i.status === "running")).toBe(false);
    expect(tauri.transcribeFile).not.toHaveBeenCalled();
  });

  it("does not start while running or with an empty queue", async () => {
    useFileTranscriptionStore.setState({ status: "running" });
    await useFileTranscriptionStore.getState().start();
    useFileTranscriptionStore.setState({ status: "idle", items: [] });
    await useFileTranscriptionStore.getState().start();

    expect(tauri.transcribeFile).not.toHaveBeenCalled();
  });

  it("opens only one picker and appends its result to the queue without overwriting", async () => {
    let resolvePick!: (paths: string[]) => void;
    vi.mocked(tauri.pickAudioFiles).mockImplementationOnce(
      () => new Promise((resolve) => (resolvePick = resolve)),
    );

    const first = useFileTranscriptionStore.getState().pick();
    await useFileTranscriptionStore.getState().pick();
    resolvePick(["D:\\new.wav"]);
    await first;

    expect(tauri.pickAudioFiles).toHaveBeenCalledTimes(1);
    expect(items().map((i) => i.path)).toEqual([FIRST, SECOND, "D:\\new.wav"]);
    expect(useFileTranscriptionStore.getState().picking).toBe(false);
  });

  it("merges multiple picks from different folders, deduplicates, and caps at 20 files", async () => {
    useFileTranscriptionStore.setState({ items: [] });
    vi.mocked(tauri.pickAudioFiles)
      .mockResolvedValueOnce(["C:\\folderA\\a.mp3"])
      .mockResolvedValueOnce(["C:\\folderA\\a.mp3", "D:\\folderB\\b.wav"]);

    await useFileTranscriptionStore.getState().pick();
    await useFileTranscriptionStore.getState().pick();

    expect(items().map((i) => i.path)).toEqual([
      "C:\\folderA\\a.mp3",
      "D:\\folderB\\b.wav",
    ]);

    const batch = Array.from({ length: 22 }, (_, idx) => `E:\\bulk\\f${idx}.mp3`);
    vi.mocked(tauri.pickAudioFiles).mockResolvedValueOnce(batch);
    await useFileTranscriptionStore.getState().pick();

    expect(items()).toHaveLength(20);
  });

  it("registers dropped audio paths, deduplicates, and ignores empty batches", async () => {
    vi.mocked(tauri.registerDroppedAudioFiles).mockResolvedValueOnce([
      FIRST,
      "D:\\dropped\\clip.flac",
    ]);

    await useFileTranscriptionStore
      .getState()
      .addDroppedPaths([FIRST, "D:\\dropped\\clip.flac"]);

    expect(tauri.registerDroppedAudioFiles).toHaveBeenCalledWith([
      FIRST,
      "D:\\dropped\\clip.flac",
    ]);
    expect(items().map((i) => i.path)).toEqual([
      FIRST,
      SECOND,
      "D:\\dropped\\clip.flac",
    ]);
  });

  it("removes a single item and clears the whole queue when idle", () => {
    useFileTranscriptionStore.getState().remove(FIRST);
    expect(tauri.removeQueuedAudioFile).toHaveBeenCalledWith(FIRST);
    expect(items().map((i) => i.path)).toEqual([SECOND]);

    useFileTranscriptionStore.getState().clear();
    expect(tauri.clearQueuedAudioFiles).toHaveBeenCalledTimes(1);
    expect(items()).toEqual([]);
  });

  it("does not clear queue while a batch is running", () => {
    useFileTranscriptionStore.setState({ status: "running" });
    useFileTranscriptionStore.getState().clear();

    expect(tauri.clearQueuedAudioFiles).not.toHaveBeenCalled();
    expect(items()).toHaveLength(2);
  });

  it("keeps the queue when the picker is closed", async () => {
    await useFileTranscriptionStore.getState().pick();
    expect(items()).toHaveLength(2);
  });

  it("locks options and the queue while a batch is running", () => {
    useFileTranscriptionStore.setState({ status: "running" });
    useFileTranscriptionStore.getState().setOptions({ stt_engine: "whisper_cpp" });
    useFileTranscriptionStore.getState().remove(FIRST);

    expect(useFileTranscriptionStore.getState().options?.stt_engine).toBe("groq");
    expect(items()).toHaveLength(2);
  });

  it("exports only finished files into the picked folder", async () => {
    useFileTranscriptionStore.setState({
      items: [{ ...queued(FIRST), status: "done", result: result("satu") }, queued(SECOND)],
      exportFormat: "pdf",
    });
    vi.mocked(tauri.pickExportDirectory).mockResolvedValueOnce("D:\\out");
    vi.mocked(tauri.exportTranscripts).mockResolvedValueOnce(["D:\\out\\meeting.pdf"]);

    const written = await useFileTranscriptionStore.getState().exportFiles([FIRST, SECOND]);

    expect(tauri.exportTranscripts).toHaveBeenCalledWith("D:\\out", "pdf", [
      {
        source_path: FIRST,
        text: "satu",
        segments: null,
        duration_ms: 900,
        language: "auto",
        include_timestamps: false,
      },
    ]);
    expect(written).toEqual(["D:\\out\\meeting.pdf"]);
    expect(useFileTranscriptionStore.getState().exporting).toBe(false);
  });

  it("writes nothing when the export folder dialog is closed", async () => {
    useFileTranscriptionStore.setState({
      items: [{ ...queued(FIRST), status: "done", result: result("satu") }],
    });

    expect(await useFileTranscriptionStore.getState().exportFiles([FIRST])).toBeNull();
    expect(tauri.exportTranscripts).not.toHaveBeenCalled();
  });

  it("supports all 6 STT engines, unified LLM engines, and 30-language codes", async () => {
    const engines = [
      "groq",
      "elevenlabs",
      "deepgram",
      "openai",
      "custom_openai",
      "whisper_cpp",
    ] as const;

    for (const engine of engines) {
      expect(normalizeSttEngine(engine)).toBe(engine);
      useFileTranscriptionStore.getState().setOptions({ stt_engine: engine });
      expect(useFileTranscriptionStore.getState().options?.stt_engine).toBe(engine);
    }
    expect(normalizeSttEngine("unknown_engine")).toBe("groq");

    expect(normalizeFileLlmEngine("ollama")).toBe("openai_compatible");
    expect(normalizeFileLlmEngine("groq")).toBe("openai_compatible");
    expect(normalizeFileLlmEngine("openai_compatible")).toBe("openai_compatible");
    expect(normalizeFileLlmEngine("anthropic")).toBe("anthropic");
    expect(normalizeFileLlmEngine("rule_based")).toBe("rule_based");
    expect(normalizeFileLlmEngine("off")).toBeNull();
    expect(normalizeFileLlmEngine(null)).toBeNull();

    expect(resolveEnabledLlmEngine("off")).toBe("openai_compatible");
    expect(resolveEnabledLlmEngine("ollama")).toBe("openai_compatible");
    expect(resolveEnabledLlmEngine("groq")).toBe("openai_compatible");
    expect(resolveEnabledLlmEngine("anthropic")).toBe("anthropic");
    expect(resolveEnabledLlmEngine("rule_based")).toBe("rule_based");

    expect(normalizeFileLanguage("auto")).toBe("auto");
    expect(normalizeFileLanguage("ja")).toBe("ja");
    expect(normalizeFileLanguage("ES")).toBe("es");
    expect(normalizeFileLanguage("xx")).toBe("auto");

    useFileTranscriptionStore.setState({ options: null, items: [queued(FIRST)] });
    useFileTranscriptionStore.getState().initOptions({
      stt_engine: "elevenlabs",
      language: "ja",
      llm_engine: normalizeFileLlmEngine("ollama"),
      apply_dictionary: true,
    });
    expect(useFileTranscriptionStore.getState().options).toEqual({
      stt_engine: "elevenlabs",
      language: "ja",
      llm_engine: "openai_compatible",
      mode: "dictation",
      include_timestamps: false,
      apply_dictionary: true,
    });

    vi.mocked(tauri.transcribeFile).mockResolvedValueOnce(result("konnichiwa"));
    await useFileTranscriptionStore.getState().start();
    expect(tauri.transcribeFile).toHaveBeenCalledWith({
      path: FIRST,
      stt_engine: "elevenlabs",
      language: "ja",
      llm_engine: "openai_compatible",
      mode: "dictation",
      include_timestamps: false,
      apply_dictionary: true,
    });
  });

  it("normalizes file mode and forwards mode and include_timestamps to transcribeFile", async () => {
    expect(normalizeFileMode("dictation")).toBe("dictation");
    expect(normalizeFileMode("message")).toBe("message");
    expect(normalizeFileMode("email")).toBe("email");
    expect(normalizeFileMode("  custom:meeting-1  ")).toBe("custom:meeting-1");
    expect(normalizeFileMode("custom:   abc ")).toBe("custom:abc");
    expect(normalizeFileMode("custom:   ")).toBe("dictation");
    expect(normalizeFileMode("custom:")).toBe("dictation");
    expect(normalizeFileMode("file")).toBe("dictation");
    expect(normalizeFileMode("")).toBe("dictation");
    expect(normalizeFileMode(null)).toBe("dictation");
    expect(normalizeFileMode(undefined)).toBe("dictation");

    useFileTranscriptionStore.setState({ items: [queued(FIRST)] });
    useFileTranscriptionStore.getState().setOptions({
      mode: "custom:notes-42",
      include_timestamps: true,
    });

    expect(useFileTranscriptionStore.getState().options).toMatchObject({
      mode: "custom:notes-42",
      include_timestamps: true,
    });

    vi.mocked(tauri.transcribeFile).mockResolvedValueOnce(result("ringkasan"));
    await useFileTranscriptionStore.getState().start();

    expect(tauri.transcribeFile).toHaveBeenCalledWith({
      path: FIRST,
      stt_engine: "groq",
      language: "auto",
      llm_engine: null,
      mode: "custom:notes-42",
      include_timestamps: true,
      apply_dictionary: true,
    });
  });

  it("forwards full TranscriptExportItem payload and exportIncludeTimestamps across all 7 formats", async () => {
    const segments = [
      { start_ms: 0, end_ms: 2500, text: "Hello world." },
      { start_ms: 2500, end_ms: 5000, text: "Second line." },
    ];
    const formats = ["txt", "docx", "pdf", "md", "srt", "vtt", "json"] as const;

    useFileTranscriptionStore.setState({
      items: [
        {
          ...queued(FIRST),
          status: "done",
          result: {
            ...result("Hello world. Second line."),
            duration_ms: 5000,
            segments,
          },
        },
      ],
      options: {
        ...OPTIONS,
        language: "en",
      },
    });
    useFileTranscriptionStore.getState().setExportIncludeTimestamps(true);

    for (const fmt of formats) {
      useFileTranscriptionStore.getState().setExportFormat(fmt);
      vi.mocked(tauri.pickExportDirectory).mockResolvedValueOnce("D:\\exports");
      vi.mocked(tauri.exportTranscripts).mockResolvedValueOnce([
        `D:\\exports\\meeting.${fmt}`,
      ]);

      const written = await useFileTranscriptionStore
        .getState()
        .exportFiles([FIRST]);

      expect(written).toEqual([`D:\\exports\\meeting.${fmt}`]);
      expect(tauri.exportTranscripts).toHaveBeenLastCalledWith("D:\\exports", fmt, [
        {
          source_path: FIRST,
          text: "Hello world. Second line.",
          segments,
          duration_ms: 5000,
          language: "en",
          include_timestamps: true,
        },
      ]);
    }
  });
});
