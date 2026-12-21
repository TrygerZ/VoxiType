import { useT } from "../../lib/i18n";
import type { StageIssue, TranscriptSegment } from "../../types/app";
import { StatusBadge } from "../ui/StatusBadge";

export type TranscriptViewTab = "formatted" | "timestamps" | "raw";

export interface TranscriptViewProps {
  text: string;
  rawText?: string | null;
  segments?: TranscriptSegment[] | null;
  activeTab: TranscriptViewTab;
  onTabChange: (tab: TranscriptViewTab) => void;
  llmIssue?: StageIssue | null;
  showRawTab?: boolean;
  className?: string;
}

const MS_PER_SECOND = 1000;
const SECONDS_PER_MINUTE = 60;
const SECONDS_PER_HOUR = 3600;

export function formatTimestamp(ms: number): string {
  const totalSeconds = Math.max(0, Math.floor(ms / MS_PER_SECOND));
  const hours = Math.floor(totalSeconds / SECONDS_PER_HOUR);
  const minutes = Math.floor((totalSeconds % SECONDS_PER_HOUR) / SECONDS_PER_MINUTE);
  const seconds = totalSeconds % SECONDS_PER_MINUTE;
  const mm = String(minutes).padStart(2, "0");
  const ss = String(seconds).padStart(2, "0");
  return hours > 0 ? `${hours}:${mm}:${ss}` : `${mm}:${ss}`;
}

function getRawText({
  text,
  rawText,
  segments,
}: {
  text: string;
  rawText?: string | null;
  segments?: TranscriptSegment[] | null;
}): string {
  if (rawText !== null && rawText !== undefined) {
    return rawText;
  }
  if (segments && segments.length > 0) {
    return segments.map((seg) => seg.raw_text ?? seg.text).join(" ");
  }
  return text;
}

export function getTranscriptCopyText({
  tab,
  text,
  rawText,
  segments,
}: {
  tab: TranscriptViewTab;
  text: string;
  rawText?: string | null;
  segments?: TranscriptSegment[] | null;
}): string {
  if (tab === "timestamps") {
    if (!segments || segments.length === 0) {
      return text;
    }
    return segments
      .map((seg) => {
        const speaker = seg.speaker ? `${seg.speaker}: ` : "";
        return `[${formatTimestamp(seg.start_ms)}] ${speaker}${seg.text}`;
      })
      .join("\n");
  }
  if (tab === "raw") {
    return getRawText({ text, rawText, segments });
  }
  return text;
}

interface TabItem {
  id: TranscriptViewTab;
  label: string;
}

export function TranscriptView({
  text,
  rawText,
  segments,
  activeTab,
  onTabChange,
  llmIssue,
  showRawTab = false,
  className = "",
}: TranscriptViewProps) {
  const t = useT();
  const hasSegments = Boolean(segments && segments.length > 0);
  const hasRaw = Boolean(
    showRawTab ||
      (rawText !== null && rawText !== undefined) ||
      segments?.some((seg) => seg.raw_text !== null && seg.raw_text !== undefined),
  );

  const tabs: TabItem[] = [{ id: "formatted", label: t("transcript.tab_formatted") }];
  if (hasSegments) {
    tabs.push({ id: "timestamps", label: t("transcript.tab_timestamps") });
  }
  if (hasRaw) {
    tabs.push({ id: "raw", label: t("transcript.tab_raw") });
  }

  const effectiveTab: TranscriptViewTab =
    activeTab === "timestamps" && !hasSegments
      ? "formatted"
      : activeTab === "raw" && !hasRaw
        ? "formatted"
        : activeTab;

  const rawBody = getRawText({ text, rawText, segments });

  return (
    <div className={`flex flex-col gap-3 ${className}`}>
      <div
        role="tablist"
        aria-label={t("transcript.view_mode")}
        className="inline-flex w-fit items-center gap-0.5 rounded-[8px] border border-vx-border-subtle bg-vx-bg-subtle p-[3px]"
      >
        {tabs.map((tab) => {
          const isActive = effectiveTab === tab.id;
          return (
            <button
              key={tab.id}
              type="button"
              role="tab"
              aria-selected={isActive}
              onClick={() => onTabChange(tab.id)}
              className={`rounded-[6px] px-2.5 py-1 text-xs font-medium leading-4 transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-vx-accent-ember ${
                isActive
                  ? "bg-vx-bg-elevated text-vx-text-primary shadow-vx-subtle"
                  : "text-vx-text-secondary hover:text-vx-text-primary"
              }`}
            >
              {tab.label}
            </button>
          );
        })}
      </div>

      {effectiveTab === "timestamps" && segments && segments.length > 0 && (
        <div role="tabpanel" className="flex flex-col gap-2">
          {llmIssue && (
            <div role="status" className="w-fit">
              <StatusBadge
                tone="warning"
                label={t("transcript.llm_fallback_warning", {
                  count: llmIssue.count,
                  total: llmIssue.total,
                })}
              />
            </div>
          )}
          <div className="flex flex-col">
            {segments.map((seg, idx) => (
              <div
                key={`${seg.start_ms}-${seg.end_ms}-${idx}`}
                className="grid grid-cols-[52px_minmax(0,1fr)] items-baseline gap-3 border-b border-vx-border-subtle/60 py-1.5 last:border-b-0"
              >
                <span className="font-mono text-xs tabular-nums text-vx-text-muted">
                  {formatTimestamp(seg.start_ms)}
                </span>
                <div className="flex min-w-0 flex-wrap items-baseline gap-1.5">
                  {seg.speaker && (
                    <StatusBadge tone="neutral" label={seg.speaker} />
                  )}
                  <span className="select-text text-[14px] leading-6 text-vx-text-primary">
                    {seg.text}
                  </span>
                </div>
              </div>
            ))}
          </div>
        </div>
      )}

      {effectiveTab === "formatted" && (
        <div role="tabpanel">
          <p className="select-text whitespace-pre-wrap text-[14px] leading-6 text-vx-text-primary">
            {text}
          </p>
        </div>
      )}

      {effectiveTab === "raw" && (
        <div role="tabpanel">
          <p className="select-text whitespace-pre-wrap text-[14px] leading-6 text-vx-text-secondary">
            {rawBody}
          </p>
        </div>
      )}
    </div>
  );
}
