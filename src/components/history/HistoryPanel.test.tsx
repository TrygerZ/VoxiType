import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { HistoryPanel } from "./HistoryPanel";
import { useCustomModesStore } from "../../stores/customModesStore";
import { useHistoryStore } from "../../stores/historyStore";
import * as tauri from "../../lib/tauri";
import { t } from "../../lib/i18n";
import type { TranscriptionEntry } from "../../types/app";

const createMockItem = (
  id: string,
  text: string,
  patch: Partial<TranscriptionEntry> = {},
): TranscriptionEntry => ({
  id,
  text_raw: text,
  text_formatted: `${text}.`,
  source_lang: "en",
  mode: "dictation",
  stt_engine: "groq",
  duration_ms: 1200,
  word_count: 2,
  character_count: 12,
  is_pinned: false,
  created_at: "2026-01-01T00:00:00Z",
  ...patch,
});

describe("HistoryPanel load more", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useCustomModesStore.getState().reset();
    useHistoryStore.setState({
      items: [createMockItem("h1", "hello")],
      loading: false,
      error: null,
      query: "",
      modeFilter: "",
      pinnedOnly: false,
      hasMore: false,
    });
  });

  it("shows the load more button when more pages exist", () => {
    useHistoryStore.setState({ hasMore: true });

    render(<HistoryPanel />);

    expect(
      screen.getByRole("button", { name: "Load more" }),
    ).toBeInTheDocument();
  });

  it("hides the load more button when there are no more pages", () => {
    useHistoryStore.setState({ hasMore: false });

    render(<HistoryPanel />);

    expect(
      screen.queryByRole("button", { name: "Load more" }),
    ).not.toBeInTheDocument();
  });

  it("exposes an accessible name on the search input", () => {
    render(<HistoryPanel />);

    expect(
      screen.getByRole("textbox", { name: t("history.search_placeholder") }),
    ).toBeInTheDocument();
  });

  it("calls loadMore when the button is clicked", async () => {
    const user = userEvent.setup();
    // A full first page keeps hasMore true after the mount load() resolves.
    const fullPage = Array.from({ length: 100 }, (_, i) =>
      createMockItem(`h${i}`, `item ${i}`),
    );
    vi.mocked(tauri.getHistory).mockResolvedValueOnce(fullPage);

    render(<HistoryPanel />);

    const loadMoreButton = await screen.findByRole("button", {
      name: "Load more",
    });
    await user.click(loadMoreButton);

    expect(tauri.getHistory).toHaveBeenCalledWith({ limit: 100, offset: 100 });
  });

  it("renders a 2-pane loading skeleton with accessible status label on initial load", () => {
    vi.mocked(tauri.getHistory).mockImplementation(() => new Promise(() => undefined));
    useHistoryStore.setState({ items: [], loading: true });

    render(<HistoryPanel />);

    expect(screen.getByRole("status", { name: t("history.loading") })).toBeInTheDocument();
  });
});

describe("HistoryPanel split editorial reader", () => {
  const itemA = createMockItem("h1", "first raw text", {
    text_formatted: "First formatted text.",
    is_pinned: true,
    mode: "message",
    app_context: "Slack",
  });
  const itemB = createMockItem("h2", "second raw transcript", {
    text_formatted: "Second formatted transcript.",
    is_pinned: false,
    mode: "email",
    app_context: "Mail",
  });

  beforeEach(() => {
    vi.clearAllMocks();
    useCustomModesStore.getState().reset();
    vi.mocked(tauri.getHistory).mockResolvedValue([itemA, itemB]);
    useHistoryStore.setState({
      items: [itemA, itemB],
      loading: false,
      error: null,
      query: "",
      modeFilter: "",
      pinnedOnly: false,
      hasMore: false,
    });
  });

  it("displays selected entry in the Editorial Reader and switches Formatted vs Raw tabs", async () => {
    const user = userEvent.setup();
    render(<HistoryPanel />);

    expect((await screen.findAllByText("First formatted text.")).length).toBeGreaterThanOrEqual(2);

    await user.click(screen.getByRole("tab", { name: "Raw" }));
    expect(screen.getByText("first raw text")).toBeInTheDocument();

    await user.click(screen.getByRole("tab", { name: "Formatted" }));
    expect(screen.getAllByText("First formatted text.").length).toBeGreaterThanOrEqual(2);

    await user.click(screen.getByRole("button", { name: /Second formatted transcript/ }));
    expect(screen.getAllByText("Second formatted transcript.").length).toBeGreaterThanOrEqual(2);
  });

  it("shows Timestamps tab only when segments exist, copies tab-aware text, and clamps back on entries without segments", async () => {
    const user = userEvent.setup();
    const writeText = vi
      .spyOn(window.navigator.clipboard, "writeText")
      .mockResolvedValue(undefined);
    const segmentedItem = createMockItem("h-ts", "raw first raw second", {
      text_formatted: "First sentence. Second sentence.",
      segments: [
        { start_ms: 0, end_ms: 5000, text: "First sentence." },
        { start_ms: 65000, end_ms: 70000, text: "Second sentence." },
      ],
    });
    vi.mocked(tauri.getHistory).mockResolvedValue([segmentedItem, itemB]);
    useHistoryStore.setState({ items: [segmentedItem, itemB] });

    render(<HistoryPanel />);

    await screen.findAllByText("First sentence. Second sentence.");
    const tsTab = screen.getByRole("tab", { name: "Timestamps" });
    await user.click(tsTab);

    expect(screen.getByText("00:00")).toBeInTheDocument();
    expect(screen.getByText("01:05")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Copy" }));
    expect(writeText).toHaveBeenCalledWith(
      "[00:00] First sentence.\n[01:05] Second sentence.",
    );

    await user.click(screen.getByRole("tab", { name: "Raw" }));
    await user.click(screen.getByRole("button", { name: /^(Copy|Copied)$/ }));
    expect(writeText).toHaveBeenLastCalledWith("raw first raw second");

    await user.click(screen.getByRole("tab", { name: "Timestamps" }));
    await user.click(screen.getByRole("button", { name: /Second formatted transcript/ }));
    expect(screen.queryByRole("tab", { name: "Timestamps" })).not.toBeInTheDocument();
    expect(screen.getByRole("tab", { name: "Formatted" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
  });

  it("resolves custom mode labels with fallback and appends saved custom modes to the mode filter", async () => {
    const user = userEvent.setup();
    const meetingMode = {
      id: "m-notes",
      name: "Meeting Notes",
      prompt: "Summarize meeting.",
      icon: "file-text",
      default_language: null,
      sort_order: 0,
      created_at: "2026-01-01T00:00:00Z",
      updated_at: "2026-01-01T00:00:00Z",
    };
    const customEntry = createMockItem("h-custom", "notes raw", {
      text_formatted: "Notes formatted.",
      mode: "custom:m-notes",
    });
    const deletedCustomEntry = createMockItem("h-deleted", "old custom", {
      text_formatted: "Old custom formatted.",
      mode: "custom:removed-id",
    });
    vi.mocked(tauri.getCustomModes).mockResolvedValueOnce([meetingMode]);
    vi.mocked(tauri.getHistory).mockResolvedValue([customEntry, deletedCustomEntry]);
    useHistoryStore.setState({ items: [customEntry, deletedCustomEntry] });

    render(<HistoryPanel />);

    expect(await screen.findByText(/Meeting Notes · 2 words/)).toBeInTheDocument();
    expect(screen.getByText(/Custom · 2 words/)).toBeInTheDocument();

    const modeFilter = screen.getByRole("combobox", {
      name: t("history.mode_filter"),
    });
    await user.selectOptions(modeFilter, "custom:m-notes");
    expect(tauri.getHistory).toHaveBeenLastCalledWith({
      limit: 100,
      offset: 0,
      mode: "custom:m-notes",
    });
  });

  it("filters between All and Pinned entries via backend getHistory", async () => {
    const user = userEvent.setup();
    vi.mocked(tauri.getHistory).mockImplementation(async (filter) =>
      filter?.pinned_only ? [itemA] : [itemA, itemB],
    );
    render(<HistoryPanel />);

    expect(await screen.findByText(/Second formatted transcript/)).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Pinned" }));
    expect(tauri.getHistory).toHaveBeenLastCalledWith({
      limit: 100,
      offset: 0,
      pinned_only: true,
    });
    expect(screen.queryByText(/Second formatted transcript/)).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "All" }));
    expect(tauri.getHistory).toHaveBeenLastCalledWith({
      limit: 100,
      offset: 0,
    });
    expect(await screen.findByText(/Second formatted transcript/)).toBeInTheDocument();
  });

  it("filters by mode via backend getHistory and resets filters from empty state", async () => {
    const user = userEvent.setup();
    vi.mocked(tauri.getHistory).mockImplementation(async (filter) =>
      filter?.mode === "file" ? [] : [itemA, itemB],
    );
    render(<HistoryPanel />);

    await screen.findByText(/Second formatted transcript/);

    await user.selectOptions(
      screen.getByRole("combobox", { name: t("history.mode_filter") }),
      "file",
    );
    expect(tauri.getHistory).toHaveBeenLastCalledWith({
      limit: 100,
      offset: 0,
      mode: "file",
    });

    const clearBtn = await screen.findByRole("button", {
      name: t("history.clear_search"),
    });
    await user.click(clearBtn);

    expect(tauri.getHistory).toHaveBeenLastCalledWith({
      limit: 100,
      offset: 0,
    });
    expect(await screen.findByText(/Second formatted transcript/)).toBeInTheDocument();
  });

  it("executes Copy, Re-inject, Pin, and Delete actions from the Editorial Reader", async () => {
    const user = userEvent.setup();
    const writeText = vi
      .spyOn(window.navigator.clipboard, "writeText")
      .mockResolvedValue(undefined);

    render(<HistoryPanel />);
    await screen.findAllByText("First formatted text.");

    await user.click(screen.getByRole("button", { name: "Copy" }));
    expect(writeText).toHaveBeenCalledWith("First formatted text.");

    await user.click(screen.getByRole("button", { name: "Re-inject" }));
    expect(tauri.reInject).toHaveBeenCalledWith("h1");

    await user.click(screen.getByRole("button", { name: "Unpin" }));
    expect(tauri.pinHistory).toHaveBeenCalledWith("h1", false);

    await user.click(screen.getByRole("button", { name: "Delete" }));
    expect(tauri.deleteHistory).toHaveBeenCalledWith("h1");
  });

  it("supports Clear unpinned button with confirmation", async () => {
    const user = userEvent.setup();
    render(<HistoryPanel />);
    await screen.findAllByText("First formatted text.");

    await user.click(screen.getByRole("button", { name: "Clear unpinned" }));
    await user.click(screen.getByRole("button", { name: "Confirm" }));
    expect(tauri.clearHistory).toHaveBeenCalledWith(true);
  });

  it("preserves a fallback option in the mode filter when a filtered custom mode was deleted", () => {
    useHistoryStore.setState({
      items: [],
      loading: false,
      error: null,
      query: "",
      modeFilter: "custom:deleted-id",
      pinnedOnly: false,
      hasMore: false,
    });

    render(<HistoryPanel />);

    const select = screen.getByRole("combobox", {
      name: t("history.mode_filter"),
    });
    expect(select).toHaveValue("custom:deleted-id");
  });
});
