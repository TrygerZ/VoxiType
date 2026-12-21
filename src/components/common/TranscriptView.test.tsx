import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import {
  TranscriptView,
  formatTimestamp,
  getTranscriptCopyText,
} from "./TranscriptView";
import type { TranscriptSegment } from "../../types/app";

const SEGMENTS: TranscriptSegment[] = [
  {
    start_ms: 0,
    end_ms: 14_000,
    text: "Welcome everyone to the Q3 roadmap review.",
    raw_text: "um welcome everyone to the q3 roadmap review",
    speaker: "Speaker 1",
  },
  {
    start_ms: 65_000,
    end_ms: 80_000,
    text: "Let us inspect latency metrics.",
    raw_text: "uh let us inspect latency metrics",
    speaker: null,
  },
];

describe("formatTimestamp & getTranscriptCopyText", () => {
  it("formats MM:SS under one hour and H:MM:SS at or above one hour", () => {
    expect(formatTimestamp(0)).toBe("00:00");
    expect(formatTimestamp(14_900)).toBe("00:14");
    expect(formatTimestamp(65_000)).toBe("01:05");
    expect(formatTimestamp(3_661_000)).toBe("1:01:01");
  });

  it("produces mode-aware clipboard text for formatted, timestamps, and raw tabs", () => {
    expect(
      getTranscriptCopyText({
        tab: "formatted",
        text: "Formatted paragraph.",
        rawText: "raw paragraph",
        segments: SEGMENTS,
      }),
    ).toBe("Formatted paragraph.");

    expect(
      getTranscriptCopyText({
        tab: "timestamps",
        text: "Formatted paragraph.",
        rawText: "raw paragraph",
        segments: SEGMENTS,
      }),
    ).toBe(
      "[00:00] Speaker 1: Welcome everyone to the Q3 roadmap review.\n[01:05] Let us inspect latency metrics.",
    );

    expect(
      getTranscriptCopyText({
        tab: "raw",
        text: "Formatted paragraph.",
        rawText: "explicit raw text",
        segments: SEGMENTS,
      }),
    ).toBe("explicit raw text");

    expect(
      getTranscriptCopyText({
        tab: "raw",
        text: "Formatted paragraph.",
        rawText: null,
        segments: SEGMENTS,
      }),
    ).toBe(
      "um welcome everyone to the q3 roadmap review uh let us inspect latency metrics",
    );
  });
});

describe("TranscriptView", () => {
  it("renders formatted, timestamps, and raw tabs and displays aligned timecodes and speaker chips", () => {
    const onTabChange = vi.fn();
    const { rerender } = render(
      <TranscriptView
        text="Welcome everyone to the Q3 roadmap review. Let us inspect latency metrics."
        rawText="um welcome everyone"
        segments={SEGMENTS}
        activeTab="timestamps"
        onTabChange={onTabChange}
        showRawTab
        llmIssue={{ count: 1, total: 2, reason: "alignment fallback" }}
      />,
    );

    expect(screen.getByText("00:00")).toBeInTheDocument();
    expect(screen.getByText("01:05")).toBeInTheDocument();
    expect(screen.getByText("Speaker 1")).toBeInTheDocument();
    expect(
      screen.getByText("Welcome everyone to the Q3 roadmap review."),
    ).toBeInTheDocument();
    expect(screen.getByRole("status")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("tab", { name: /formatted/i }));
    expect(onTabChange).toHaveBeenCalledWith("formatted");

    rerender(
      <TranscriptView
        text="Formatted body only"
        rawText="Raw body only"
        segments={null}
        activeTab="formatted"
        onTabChange={onTabChange}
        showRawTab
      />,
    );

    // Timestamps tab is hidden when no segments exist.
    expect(
      screen.queryByRole("tab", { name: /timestamp/i }),
    ).not.toBeInTheDocument();
    expect(screen.getByText("Formatted body only")).toBeInTheDocument();
  });
});
