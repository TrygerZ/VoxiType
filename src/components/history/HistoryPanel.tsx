import { useEffect, useRef, useState } from "react";
import { History as HistoryIcon, Pin, Search, Trash2 } from "lucide-react";

import { downloadBlob } from "../../lib/downloadBlob";
import { modeLabel, type Translate, useT } from "../../lib/i18n";
import { invokeAction } from "../../lib/invokeAction";
import { formatCustomModeId, parseCustomModeId } from "../../lib/modeTemplates";
import { exportHistory, reInject } from "../../lib/tauri";
import { useCustomModesStore } from "../../stores/customModesStore";
import { useHistoryStore } from "../../stores/historyStore";
import type { CustomMode, TranscriptionEntry } from "../../types/app";
import {
  getTranscriptCopyText,
  TranscriptView,
  type TranscriptViewTab,
} from "../common/TranscriptView";
import { Button } from "../ui/Button";
import { IconButton } from "../ui/IconButton";
import { Select } from "../ui/Select";
import { StatusBadge } from "../ui/StatusBadge";
import { toast } from "../ui/Toast";

const COPY_FEEDBACK_MS = 1200;
const SKELETON_CARD_COUNT = 4;

function formatDateTime(dateStr?: string | null): string {
  if (!dateStr) return "";
  const d = new Date(dateStr);
  if (isNaN(d.getTime())) return "";
  const pad = (n: number) => n.toString().padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function formatDurationMs(ms?: number | null): string {
  if (!ms || ms <= 0) return "";
  const totalSec = Math.floor(ms / 1000);
  const mins = Math.floor(totalSec / 60)
    .toString()
    .padStart(2, "0");
  const secs = (totalSec % 60).toString().padStart(2, "0");
  return `${mins}:${secs}`;
}

function resolveHistoryModeLabel(
  t: Translate,
  mode: string,
  customModes: readonly CustomMode[],
): string {
  const customId = parseCustomModeId(mode);
  if (customId) {
    const found = customModes.find((m) => m.id === customId);
    return found ? found.name : t("home.custom_modes_btn");
  }
  return modeLabel(t, mode);
}

function buildEntryMeta(
  item: TranscriptionEntry,
  t: Translate,
  customModes: readonly CustomMode[],
): string {
  return [
    resolveHistoryModeLabel(t, item.mode, customModes),
    item.app_context ?? "",
    t("history.words_suffix", { count: item.word_count }),
    formatDateTime(item.created_at),
  ]
    .filter(Boolean)
    .join(" \u00b7 ");
}

function HistoryLoadingSkeleton({ label }: { label: string }) {
  return (
    <div
      role="status"
      aria-label={label}
      className="grid grid-cols-1 gap-4 md:grid-cols-[minmax(240px,0.42fr)_minmax(0,0.58fr)] lg:grid-cols-[minmax(0,0.44fr)_minmax(0,0.56fr)] flex-1 min-h-0"
    >
      <span className="sr-only">{label}</span>
      <div className="flex flex-col gap-2 pr-1">
        {Array.from({ length: SKELETON_CARD_COUNT }, (_, idx) => (
          <div
            key={idx}
            className="h-[76px] rounded-[8px] border border-vx-border-subtle bg-vx-bg-surface px-3.5 py-3 flex flex-col justify-between"
          >
            <div className="h-3.5 w-4/5 rounded bg-vx-bg-elevated animate-pulse motion-reduce:animate-none" />
            <div className="h-3 w-1/2 rounded bg-vx-bg-elevated animate-pulse motion-reduce:animate-none" />
          </div>
        ))}
      </div>
      <div className="min-h-[260px] rounded-[12px] border border-vx-border-subtle bg-vx-bg-surface px-4 py-4 sm:px-5 sm:py-[18px] flex flex-col gap-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="h-6 w-40 rounded bg-vx-bg-elevated animate-pulse motion-reduce:animate-none" />
          <div className="h-8 w-44 rounded bg-vx-bg-elevated animate-pulse motion-reduce:animate-none" />
        </div>
        <div className="h-8 w-52 rounded-[8px] bg-vx-bg-elevated animate-pulse motion-reduce:animate-none" />
        <div className="flex flex-col gap-2.5 pt-1">
          <div className="h-4 w-full rounded bg-vx-bg-elevated animate-pulse motion-reduce:animate-none" />
          <div className="h-4 w-11/12 rounded bg-vx-bg-elevated animate-pulse motion-reduce:animate-none" />
          <div className="h-4 w-3/4 rounded bg-vx-bg-elevated animate-pulse motion-reduce:animate-none" />
        </div>
      </div>
    </div>
  );
}

function HistoryToolbar({
  t,
  query,
  modeFilter,
  customModes,
  pinnedOnly,
  onSearch,
  onModeChange,
  onPinnedChange,
}: {
  t: Translate;
  query: string;
  modeFilter: string;
  customModes: readonly CustomMode[];
  pinnedOnly: boolean;
  onSearch: (q: string) => void;
  onModeChange: (mode: string) => void;
  onPinnedChange: (pinned: boolean) => void;
}) {
  const baseModeOptions = [
    { value: "", label: t("history.all_modes") },
    { value: "dictation", label: t("settings.modes.dictation") },
    { value: "message", label: t("settings.modes.message") },
    { value: "email", label: t("settings.modes.email") },
    { value: "file", label: t("settings.modes.file") },
    ...customModes.map((mode) => ({
      value: formatCustomModeId(mode.id),
      label: mode.name,
    })),
  ];
  const modeOptions =
    modeFilter &&
    parseCustomModeId(modeFilter) !== null &&
    !baseModeOptions.some((opt) => opt.value === modeFilter)
      ? [...baseModeOptions, { value: modeFilter, label: t("home.custom_modes_btn") }]
      : baseModeOptions;

  const segmentBtn = (active: boolean) =>
    `h-7 px-2.5 rounded-[5px] text-xs font-medium inline-flex items-center justify-center transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-vx-accent-ember ${
      active
        ? "bg-vx-bg-elevated text-vx-text-primary shadow-vx-subtle"
        : "text-vx-text-secondary hover:text-vx-text-primary"
    }`;

  return (
    <div className="flex flex-wrap items-center gap-2.5">
      <div className="relative flex-1 min-w-[180px]">
        <Search className="pointer-events-none absolute left-3 top-1/2 h-[15px] w-[15px] -translate-y-1/2 text-vx-text-muted" />
        <input
          aria-label={t("history.search_placeholder")}
          placeholder={t("history.search_placeholder")}
          value={query}
          onChange={(e) => onSearch(e.target.value)}
          className="h-9 w-full rounded-[8px] border border-vx-border-default bg-vx-bg-subtle pl-9 pr-3 text-[13px] leading-[18px] text-vx-text-primary placeholder:text-vx-text-muted focus:border-vx-accent-ember focus:outline-none focus:ring-1 focus:ring-vx-accent-ember"
        />
      </div>

      <Select
        aria-label={t("history.mode_filter")}
        options={modeOptions}
        value={modeFilter}
        onChange={(e) => onModeChange(e.target.value)}
        className="w-[136px] sm:w-[150px]"
      />

      <div className="bg-vx-bg-subtle border border-vx-border-default rounded-[8px] p-[3px] flex items-center gap-0.5 shrink-0">
        <button
          type="button"
          aria-pressed={!pinnedOnly}
          onClick={() => onPinnedChange(false)}
          className={segmentBtn(!pinnedOnly)}
        >
          {t("history.filter_all")}
        </button>
        <button
          type="button"
          aria-pressed={pinnedOnly}
          onClick={() => onPinnedChange(true)}
          className={segmentBtn(pinnedOnly)}
        >
          {t("history.filter_pinned")}
        </button>
      </div>
    </div>
  );
}

function HistoryEntryCard({
  t,
  item,
  customModes,
  selected,
  onSelect,
}: {
  t: Translate;
  item: TranscriptionEntry;
  customModes: readonly CustomMode[];
  selected: boolean;
  onSelect: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onSelect}
      aria-current={selected ? "true" : undefined}
      className={`rounded-[8px] px-3.5 py-3 text-left flex flex-col gap-1.5 transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-vx-accent-ember ${
        selected
          ? "bg-vx-bg-elevated border border-vx-border-strong"
          : "bg-vx-bg-surface border border-vx-border-subtle hover:border-vx-border-default"
      }`}
    >
      <div className="flex items-start justify-between gap-2">
        <p className="line-clamp-2 text-[13px] leading-[18px] text-vx-text-primary">
          {item.text_formatted || item.text_raw}
        </p>
        {item.is_pinned && (
          <Pin
            className="h-[13px] w-[13px] shrink-0 text-vx-accent-ember mt-0.5"
            aria-hidden="true"
          />
        )}
      </div>
      <span className="text-xs leading-4 text-vx-text-muted">
        {buildEntryMeta(item, t, customModes)}
      </span>
    </button>
  );
}

function HistoryEditorialReader({
  t,
  selected,
  readerTab,
  copied,
  onTabChange,
  onTogglePin,
  onCopy,
  onReInject,
  onDelete,
}: {
  t: Translate;
  selected: TranscriptionEntry | null;
  readerTab: TranscriptViewTab;
  copied: string | null;
  onTabChange: (tab: TranscriptViewTab) => void;
  onTogglePin: (item: TranscriptionEntry) => void;
  onCopy: (id: string, text: string) => void;
  onReInject: (id: string) => void;
  onDelete: (id: string) => void;
}) {
  if (!selected) {
    return (
      <div className="bg-vx-bg-surface border border-vx-border-default rounded-[12px] px-5 py-[18px] flex flex-col items-center justify-center min-w-0 text-center">
        <p className="text-sm text-vx-text-muted">{t("history.empty_reader")}</p>
      </div>
    );
  }

  const hasSegments = Boolean(selected.segments && selected.segments.length > 0);
  const effectiveTab: TranscriptViewTab =
    readerTab === "timestamps" && !hasSegments ? "formatted" : readerTab;
  const formattedText = selected.text_formatted || selected.text_raw;
  const copyText = getTranscriptCopyText({
    tab: effectiveTab,
    text: formattedText,
    rawText: selected.text_raw,
    segments: selected.segments,
  });
  const engineLabel = [selected.stt_engine, selected.llm_engine]
    .filter(Boolean)
    .join(" + ");
  const durationLabel = formatDurationMs(selected.duration_ms);
  const wordsLabel = t("history.words_suffix", { count: selected.word_count });
  const emberMeta = durationLabel
    ? `${durationLabel} \u00b7 ${wordsLabel}`
    : wordsLabel;

  return (
    <div className="bg-vx-bg-surface border border-vx-border-default rounded-[12px] px-4 py-4 sm:px-5 sm:py-[18px] min-h-[220px] md:min-h-0 flex flex-col gap-3.5 min-w-0 overflow-y-auto">
      <div className="flex flex-wrap items-center justify-between gap-2.5 sm:gap-3">
        <div className="flex flex-wrap items-center gap-1.5">
          {selected.app_context && (
            <StatusBadge tone="neutral" label={selected.app_context} />
          )}
          {engineLabel && <StatusBadge tone="neutral" label={engineLabel} />}
          <StatusBadge tone="ember" label={emberMeta} />
        </div>

        <div className="flex flex-wrap items-center gap-1.5 shrink-0">
          <IconButton
            size="md"
            tone="ghost"
            label={
              selected.is_pinned
                ? t("history.unpin_tooltip")
                : t("history.pin_tooltip")
            }
            className={
              selected.is_pinned
                ? "text-vx-accent-ember hover:text-vx-accent-ember"
                : ""
            }
            icon={<Pin className="h-3.5 w-3.5" />}
            onClick={() => onTogglePin(selected)}
          />
          <Button
            variant="primary"
            size="sm"
            onClick={() => onCopy(selected.id, copyText)}
          >
            {copied === selected.id
              ? t("history.copied")
              : t("history.copy_tooltip")}
          </Button>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => onReInject(selected.id)}
          >
            {t("history.re_inject_tooltip")}
          </Button>
          <IconButton
            size="md"
            tone="danger"
            label={t("history.delete_tooltip")}
            icon={<Trash2 className="h-3.5 w-3.5" />}
            onClick={() => onDelete(selected.id)}
          />
        </div>
      </div>

      <TranscriptView
        text={formattedText}
        rawText={selected.text_raw}
        segments={selected.segments}
        activeTab={effectiveTab}
        onTabChange={onTabChange}
        showRawTab
        className="flex-1"
      />
    </div>
  );
}

export function HistoryPanel() {
  const t = useT();
  const items = useHistoryStore((s) => s.items);
  const loading = useHistoryStore((s) => s.loading);
  const error = useHistoryStore((s) => s.error);
  const query = useHistoryStore((s) => s.query);
  const modeFilter = useHistoryStore((s) => s.modeFilter);
  const pinnedOnly = useHistoryStore((s) => s.pinnedOnly);
  const load = useHistoryStore((s) => s.load);
  const loadMore = useHistoryStore((s) => s.loadMore);
  const hasMore = useHistoryStore((s) => s.hasMore);
  const search = useHistoryStore((s) => s.search);
  const setModeFilter = useHistoryStore((s) => s.setModeFilter);
  const setPinnedOnly = useHistoryStore((s) => s.setPinnedOnly);
  const resetFilters = useHistoryStore((s) => s.resetFilters);
  const remove = useHistoryStore((s) => s.remove);
  const clear = useHistoryStore((s) => s.clear);
  const togglePin = useHistoryStore((s) => s.togglePin);
  const customModes = useCustomModesStore((s) => s.modes);
  const customModesLoaded = useCustomModesStore((s) => s.loaded);
  const customModesLoading = useCustomModesStore((s) => s.loading);
  const loadCustomModes = useCustomModesStore((s) => s.load);

  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [readerTab, setReaderTab] = useState<TranscriptViewTab>("formatted");
  const [copied, setCopied] = useState<string | null>(null);
  const [confirmingClear, setConfirmingClear] = useState(false);
  const [clearing, setClearing] = useState(false);
  const copyTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    if (!customModesLoaded && !customModesLoading) {
      void loadCustomModes();
    }
  }, [customModesLoaded, customModesLoading, loadCustomModes]);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current) clearTimeout(copyTimerRef.current);
    };
  }, []);

  const handleClear = async () => {
    setClearing(true);
    try {
      await invokeAction(() => clear(true));
    } finally {
      setClearing(false);
      setConfirmingClear(false);
    }
  };

  const handleExport = async (fmt: "json" | "csv") => {
    await invokeAction(async () => {
      const data = await exportHistory(fmt);
      const filename = `voxitype-history.${fmt}`;
      const mimeType = fmt === "json" ? "application/json" : "text/csv";
      downloadBlob(data, filename, mimeType);
      toast(t("file.exported", { count: 1 }), "success", undefined, filename);
    });
  };

  const handleCopy = async (id: string, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      toast(t("file.copy_failed"), "error");
      return;
    }
    if (copyTimerRef.current) {
      clearTimeout(copyTimerRef.current);
      copyTimerRef.current = null;
    }
    setCopied(id);
    copyTimerRef.current = setTimeout(() => {
      setCopied((c) => (c === id ? null : c));
      copyTimerRef.current = null;
    }, COPY_FEEDBACK_MS);
  };

  const hasActiveFilter = Boolean(query.trim() || modeFilter || pinnedOnly);
  const selected =
    items.find((item) => item.id === selectedId) ?? items[0] ?? null;

  return (
    <div className="mx-auto flex min-h-full md:h-full w-full max-w-5xl flex-col gap-4 sm:gap-5 px-4 sm:px-6 lg:px-8 pt-5 sm:pt-7 pb-24 vx-panel-reveal">
      <header className="flex flex-wrap items-start justify-between gap-3 sm:gap-4">
        <div className="flex flex-col gap-0.5">
          <h1 className="text-[22px] font-semibold leading-7 tracking-[-0.02em] text-vx-text-primary">
            {t("history.title")}
          </h1>
          <p className="text-[13px] leading-[18px] text-vx-text-secondary">
            {t("history.subtitle_v2")}
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2 shrink-0">
          <Button
            variant="secondary"
            size="sm"
            onClick={() => void handleExport("json")}
            title={t("history.export_json")}
          >
            {t("history.export_json")}
          </Button>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => void handleExport("csv")}
            title={t("history.export_csv")}
          >
            {t("history.export_csv")}
          </Button>
          {confirmingClear ? (
            <>
              <Button
                variant="danger"
                size="sm"
                onClick={() => void handleClear()}
                disabled={clearing}
              >
                {clearing ? t("history.clearing") : t("history.confirm")}
              </Button>
              <Button
                variant="ghost"
                size="sm"
                onClick={() => setConfirmingClear(false)}
                disabled={clearing}
              >
                {t("history.cancel")}
              </Button>
            </>
          ) : (
            <Button
              variant="danger"
              size="sm"
              onClick={() => setConfirmingClear(true)}
              disabled={items.length === 0}
              title={t("history.clear_tooltip")}
            >
              {t("history.clear_unpinned")}
            </Button>
          )}
        </div>
      </header>

      <HistoryToolbar
        t={t}
        query={query}
        modeFilter={modeFilter}
        customModes={customModes}
        pinnedOnly={pinnedOnly}
        onSearch={(q) => void search(q)}
        onModeChange={(mode) => void setModeFilter(mode)}
        onPinnedChange={(pinned) => void setPinnedOnly(pinned)}
      />

      {loading && items.length === 0 ? (
        <HistoryLoadingSkeleton label={t("history.loading")} />
      ) : error && !loading ? (
        <div className="flex flex-col items-center justify-center gap-3 py-16 text-center">
          <div className="max-w-md space-y-1">
            <p className="text-sm font-semibold text-vx-text-primary">
              {t("error.history_load_failed")}
            </p>
            <p className="font-mono text-xs break-all text-vx-text-muted">
              {error}
            </p>
          </div>
          <Button size="sm" onClick={() => void load()}>
            {t("error.retry")}
          </Button>
        </div>
      ) : items.length === 0 ? (
        <div className="flex flex-1 flex-col items-center justify-center gap-2 py-20 text-center">
          <HistoryIcon className="h-10 w-10 text-vx-text-muted opacity-40" />
          {!hasActiveFilter ? (
            <p className="text-sm text-vx-text-muted">{t("history.empty")}</p>
          ) : (
            <>
              <p className="text-sm text-vx-text-muted">
                {query.trim()
                  ? t("history.no_results", { query })
                  : t("history.no_results_mode")}
              </p>
              <Button size="sm" onClick={() => void resetFilters()}>
                {t("history.clear_search")}
              </Button>
            </>
          )}
        </div>
      ) : (
        <div className="grid grid-cols-1 gap-4 md:grid-cols-[minmax(240px,0.42fr)_minmax(0,0.58fr)] lg:grid-cols-[minmax(0,0.44fr)_minmax(0,0.56fr)] flex-1 min-h-0">
          <div
            className={`flex flex-col gap-2 overflow-y-auto pr-1 max-h-[220px] md:max-h-none transition-opacity ${
              loading ? "opacity-60" : ""
            }`}
          >
            {items.map((item) => (
              <HistoryEntryCard
                key={item.id}
                t={t}
                item={item}
                customModes={customModes}
                selected={selected?.id === item.id}
                onSelect={() => setSelectedId(item.id)}
              />
            ))}
            {hasMore && (
              <div className="flex justify-center pt-2">
                <Button
                  size="sm"
                  variant="secondary"
                  disabled={loading}
                  onClick={() => void loadMore()}
                >
                  {t("history.load_more")}
                </Button>
              </div>
            )}
          </div>

          <HistoryEditorialReader
            t={t}
            selected={selected}
            readerTab={readerTab}
            copied={copied}
            onTabChange={setReaderTab}
            onTogglePin={(item) =>
              void invokeAction(() => togglePin(item.id, !item.is_pinned))
            }
            onCopy={(id, text) => void handleCopy(id, text)}
            onReInject={(id) => void invokeAction(() => reInject(id))}
            onDelete={(id) => void invokeAction(() => remove(id))}
          />
        </div>
      )}
    </div>
  );
}
