import { useEffect, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { ChevronDown, Upload } from "lucide-react";

import { invokeAction } from "../../lib/invokeAction";
import { type Translate, useT } from "../../lib/i18n";
import { formatCustomModeId } from "../../lib/modeTemplates";
import {
  type ApiBaseUrlValidation,
  type EncryptedApiKeyKey,
  getLlmPreset,
  getSttProvider,
  STT_PROVIDERS,
  validateApiBaseUrl,
} from "../../lib/providers";
import { getStringSetting } from "../../lib/settingsGuards";
import { useCustomModesStore } from "../../stores/customModesStore";
import {
  type FileItem,
  type FileLlmEngineId,
  normalizeFileLanguage,
  normalizeFileMode,
  normalizeSttEngine,
  resolveEnabledLlmEngine,
  useFileTranscriptionStore,
} from "../../stores/fileTranscriptionStore";
import { useSettingsStore } from "../../stores/settingsStore";
import type {
  LlmEngineId,
  Settings,
  SttEngineId,
  TranscriptExportFormat,
} from "../../types/app";
import { Button } from "../ui/Button";
import { LanguageSelect } from "../ui/LanguageSelect";
import { Select } from "../ui/Select";
import { StatusBadge } from "../ui/StatusBadge";
import { Switch } from "../ui/Switch";
import { toast } from "../ui/Toast";
import { FileQueueItem, IssueNote } from "./FileQueueItem";

const MAX_BATCH_FILES = 20;

const STT_OPTIONS: { value: SttEngineId; label: string }[] = STT_PROVIDERS.map(
  (provider) => ({
    value: provider.id,
    label: provider.name,
  }),
);

const EXPORT_DOCUMENT_FORMATS: {
  value: TranscriptExportFormat;
  labelKey: string;
}[] = [
  { value: "txt", labelKey: "file.export_format_txt" },
  { value: "docx", labelKey: "file.export_format_docx" },
  { value: "pdf", labelKey: "file.export_format_pdf" },
  { value: "md", labelKey: "file.export_format_md" },
];

const EXPORT_SUBTITLE_FORMATS: {
  value: TranscriptExportFormat;
  labelKey: string;
}[] = [
  { value: "srt", labelKey: "file.export_format_srt" },
  { value: "vtt", labelKey: "file.export_format_vtt" },
  { value: "json", labelKey: "file.export_format_json" },
];

const ALL_EXPORT_FORMATS: readonly TranscriptExportFormat[] = [
  ...EXPORT_DOCUMENT_FORMATS.map((fmt) => fmt.value),
  ...EXPORT_SUBTITLE_FORMATS.map((fmt) => fmt.value),
];

const DOCUMENT_TIMESTAMP_FORMATS = new Set<TranscriptExportFormat>([
  "txt",
  "docx",
  "pdf",
]);
const SUBTITLE_FORMATS = new Set<TranscriptExportFormat>(["srt", "vtt"]);

const URL_VALIDATION_KEY: Record<Exclude<ApiBaseUrlValidation, "ok">, string> = {
  empty: "validation.url_empty",
  invalid_url: "validation.url_invalid",
  https_required: "validation.url_https_required",
  loopback_required: "validation.url_loopback_required",
  forbidden_host: "validation.url_forbidden_host",
};

const pickOption = <T extends string>(
  allowed: readonly T[],
  value: string,
  fallback: T,
): T => allowed.find((v) => v === value) ?? fallback;

function isApiKeySet(settings: Settings, key: EncryptedApiKeyKey): boolean {
  return settings[`${key}_set`] === true;
}

function defaultsFrom(settings: Settings) {
  return {
    stt_engine: normalizeSttEngine(settings.stt_engine),
    language: normalizeFileLanguage(settings.stt_language),
    llm_engine: null,
    mode: normalizeFileMode(settings.active_mode),
    include_timestamps: false,
    apply_dictionary: true,
  };
}

function missingSttSetupReason(
  t: Translate,
  settings: Settings,
  stt: SttEngineId,
): string | null {
  if (stt === "whisper_cpp") {
    const binary = getStringSetting(settings.whisper_cpp_binary_path, "").trim();
    const model = getStringSetting(settings.whisper_cpp_model_path, "").trim();
    return !binary || !model ? t("file.needs_whisper") : null;
  }

  if (stt === "custom_openai") {
    const baseUrl = getStringSetting(settings.custom_stt_base_url, "");
    if (validateApiBaseUrl(baseUrl) !== "ok") {
      return t("file.needs_custom_url");
    }
    return null;
  }

  if (stt === "groq") {
    return isApiKeySet(settings, "groq_api_key") ? null : t("file.needs_groq_key");
  }

  const provider = getSttProvider(stt);
  if (provider?.apiKeySetting && !isApiKeySet(settings, provider.apiKeySetting)) {
    return t("file.needs_provider_key", { provider: provider.name });
  }
  return null;
}

function hasOpenAiCompatibleKey(
  settings: Settings,
  apiKeySetting: EncryptedApiKeyKey,
  canReuseSttKey?: "groq" | "openai",
): boolean {
  if (!canReuseSttKey) {
    return isApiKeySet(settings, apiKeySetting);
  }
  const sttKeySetting: EncryptedApiKeyKey =
    canReuseSttKey === "groq" ? "groq_api_key" : "openai_api_key";
  if (settings.llm_reuse_stt_key === true) {
    return isApiKeySet(settings, sttKeySetting);
  }
  if (settings.llm_reuse_stt_key === false) {
    return isApiKeySet(settings, apiKeySetting);
  }
  return isApiKeySet(settings, sttKeySetting) || isApiKeySet(settings, apiKeySetting);
}

function missingLlmSetupReason(
  t: Translate,
  settings: Settings,
  llm: LlmEngineId | null,
): string | null {
  if (!llm || llm === "off" || llm === "rule_based") return null;

  if (llm === "anthropic") {
    return isApiKeySet(settings, "anthropic_api_key")
      ? null
      : t("file.needs_provider_key", { provider: "Anthropic Claude" });
  }

  const presetId = getStringSetting(settings.llm_provider, "groq");
  const candidate = getLlmPreset(presetId);
  const preset =
    candidate && candidate.engine === "openai_compatible"
      ? candidate
      : getLlmPreset("groq");
  if (!preset) return null;

  const isStoredSamePreset = candidate?.id === preset.id;
  const rawBaseUrl = isStoredSamePreset
    ? getStringSetting(settings.llm_base_url, preset.baseUrl)
    : preset.baseUrl;
  const effectiveBaseUrl = rawBaseUrl.trim() || preset.baseUrl;
  const urlStatus = validateApiBaseUrl(effectiveBaseUrl, preset.isLocal);
  if (urlStatus !== "ok") {
    return t(URL_VALIDATION_KEY[urlStatus]);
  }

  if (preset.isLocal) return null;

  if (!hasOpenAiCompatibleKey(settings, preset.apiKeySetting, preset.canReuseSttKey)) {
    return t("file.needs_provider_key", { provider: preset.name });
  }
  return null;
}

/** Setup the chosen engines still need; checked before starting a long job. */
function missingSetupReason(
  t: Translate,
  settings: Settings,
  stt: SttEngineId,
  llm: LlmEngineId | null,
): string | null {
  return (
    missingSttSetupReason(t, settings, stt) ??
    missingLlmSetupReason(t, settings, llm)
  );
}

function hasPartialIssue(item: FileItem): boolean {
  return Boolean(item.result?.stt_issue || item.result?.llm_issue);
}

function QueueHeaderBadge({
  t,
  items,
  busy,
}: {
  t: Translate;
  items: FileItem[];
  busy: boolean;
}) {
  const runningIndex = items.findIndex((item) => item.status === "running");
  const warningOrErrorCount = items.filter(
    (item) => item.status === "error" || hasPartialIssue(item),
  ).length;
  const doneCount = items.filter(
    (item) => item.status === "done" && !hasPartialIssue(item),
  ).length;

  if (busy) {
    return (
      <StatusBadge
        tone="ember"
        label={t("file.badge_running", {
          done: Math.max(1, runningIndex + 1),
          total: items.length,
        })}
      />
    );
  }
  if (warningOrErrorCount > 0 && doneCount > 0) {
    return (
      <StatusBadge
        tone="neutral"
        label={t("file.badge_completed_warning", {
          completed: doneCount,
          warnings: warningOrErrorCount,
        })}
      />
    );
  }
  return (
    <StatusBadge
      tone="neutral"
      label={t("file.badge_count", {
        count: items.length,
        max: MAX_BATCH_FILES,
      })}
    />
  );
}

export function FileTranscriptionPanel() {
  const t = useT();
  const settings = useSettingsStore((s) => s.settings);
  const customModes = useCustomModesStore((s) => s.modes);
  const customModesLoaded = useCustomModesStore((s) => s.loaded);
  const customModesLoading = useCustomModesStore((s) => s.loading);
  const loadCustomModes = useCustomModesStore((s) => s.load);
  const store = useFileTranscriptionStore();
  const {
    items,
    options,
    picking,
    status,
    cancelled,
    exportFormat,
    exportIncludeTimestamps,
    exporting,
    initOptions,
  } = store;
  const [isDragging, setIsDragging] = useState(false);

  useEffect(() => {
    initOptions(defaultsFrom(settings));
  }, [initOptions, settings]);

  useEffect(() => {
    if (!customModesLoaded && !customModesLoading) {
      void loadCustomModes();
    }
  }, [customModesLoaded, customModesLoading, loadCustomModes]);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | null = null;

    try {
      void getCurrentWebview()
        .onDragDropEvent((event) => {
          if (!active) return;
          const { type } = event.payload;
          if (type === "enter" || type === "over") {
            setIsDragging(true);
          } else if (type === "leave") {
            setIsDragging(false);
          } else if (type === "drop") {
            setIsDragging(false);
            const paths = event.payload.paths;
            const current = useFileTranscriptionStore.getState();
            if (current.status === "idle" && paths.length > 0) {
              void current.addDroppedPaths(paths);
            }
          }
        })
        .then((fn) => {
          if (!active) {
            fn();
          } else {
            unlisten = fn;
          }
        })
        .catch(() => {});
    } catch {
      // Non-Tauri browser/test runtimes without webview internals.
    }

    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  if (!options) return null;

  const busy = status !== "idle";
  const llmEnabled = options.llm_engine !== null;
  const setupReason = missingSetupReason(
    t,
    settings,
    options.stt_engine,
    options.llm_engine,
  );
  const pendingCount = items.filter((item) => item.status !== "done").length;
  const finishedItems = items.filter((item) => item.result);
  const finishedPaths = finishedItems.map((item) => item.path);
  const hasAnySegments = finishedItems.some((item) =>
    Boolean(item.result?.segments && item.result.segments.length > 0),
  );
  const hasMissingSegments = finishedItems.some(
    (item) => !item.result?.segments || item.result.segments.length === 0,
  );
  const showIncludeTimestampsToggle =
    DOCUMENT_TIMESTAMP_FORMATS.has(exportFormat) && hasAnySegments;
  const showSegmentsUnavailableNote =
    SUBTITLE_FORMATS.has(exportFormat) && hasMissingSegments;
  const modeOptions = [
    { value: "dictation", label: t("settings.modes.dictation") },
    { value: "message", label: t("settings.modes.message") },
    { value: "email", label: t("settings.modes.email") },
    ...customModes.map((mode) => ({
      value: formatCustomModeId(mode.id),
      label: mode.name,
    })),
  ];
  const normalizedMode = normalizeFileMode(options.mode);
  const effectiveMode = modeOptions.some((o) => o.value === normalizedMode)
    ? normalizedMode
    : "dictation";
  const llmOptions: { value: FileLlmEngineId; label: string }[] = [
    {
      value: "openai_compatible",
      label: t("settings.llm.engine_openai_compatible"),
    },
    {
      value: "anthropic",
      label: t("settings.llm.engine_anthropic"),
    },
    {
      value: "rule_based",
      label: t("settings.llm.engine_rule_based"),
    },
  ];

  const handleExport = (paths: string[]) =>
    void invokeAction(async () => {
      const written = await store.exportFiles(paths);
      if (written && written.length > 0) {
        const dir = written[0].replace(/[\\/][^\\/]+$/, "");
        toast(
          t("file.exported", { count: written.length }),
          "success",
          undefined,
          dir || undefined,
        );
      }
    });

  return (
    <div className="mx-auto flex w-full max-w-5xl flex-col gap-4 px-4 sm:px-6 lg:px-8 pt-5 sm:pt-7 pb-24 vx-panel-reveal">
      <header className="flex flex-wrap items-start justify-between gap-3 sm:gap-4">
        <div className="flex flex-col gap-0.5">
          <h1 className="text-[22px] font-semibold leading-7 tracking-[-0.02em] text-vx-text-primary">
            {t("file.title")}
          </h1>
          <p className="text-[13px] leading-[18px] text-vx-text-secondary">
            {t("file.subtitle_v2")}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2 shrink-0">
          <QueueHeaderBadge t={t} items={items} busy={busy} />
          {items.length > 0 && (
            <>
              <Button
                variant="secondary"
                size="sm"
                onClick={() => void invokeAction(store.pick)}
                disabled={busy || picking || items.length >= MAX_BATCH_FILES}
              >
                {picking ? t("file.picking") : t("file.add_files")}
              </Button>
              {!busy && (
                <Button variant="ghost" size="sm" onClick={store.clear}>
                  {t("file.clear")}
                </Button>
              )}
            </>
          )}
        </div>
      </header>

      <div className="bg-vx-bg-surface border border-vx-border-subtle rounded-[12px] px-3.5 py-2.5 flex flex-wrap items-center justify-between gap-3">
        <div className="flex flex-wrap items-center gap-2.5">
          <Select
            aria-label={t("file.stt_engine")}
            options={STT_OPTIONS}
            value={options.stt_engine}
            disabled={busy}
            className="w-auto py-1.5 text-xs"
            onChange={(e) =>
              store.setOptions({
                stt_engine: normalizeSttEngine(e.target.value),
              })
            }
          />
          <LanguageSelect
            ariaLabel={t("file.language")}
            value={options.language}
            includeAuto
            disabled={busy}
            className="w-44 max-w-full"
            onChange={(language) =>
              store.setOptions({
                language: normalizeFileLanguage(language),
              })
            }
          />
          <Switch
            checked={llmEnabled}
            label={t("file.llm_short")}
            ariaLabel={t("file.llm_toggle")}
            disabled={busy}
            onChange={(on) =>
              store.setOptions({
                llm_engine: on
                  ? resolveEnabledLlmEngine(settings.llm_engine)
                  : null,
              })
            }
          />
          {llmEnabled && options.llm_engine && (
            <>
              <Select
                aria-label={t("file.llm_engine")}
                options={llmOptions}
                value={options.llm_engine}
                disabled={busy}
                className="w-auto py-1.5 text-xs"
                onChange={(e) =>
                  store.setOptions({
                    llm_engine: resolveEnabledLlmEngine(e.target.value),
                  })
                }
              />
              <Select
                aria-label={t("file.mode_label")}
                options={modeOptions}
                value={effectiveMode}
                disabled={busy}
                className="w-auto max-w-[180px] py-1.5 text-xs"
                onChange={(e) => store.setOptions({ mode: e.target.value })}
              />
            </>
          )}
          <Switch
            checked={Boolean(options.include_timestamps)}
            label={t("file.timestamps_short")}
            ariaLabel={t("file.timestamps_toggle")}
            disabled={busy}
            onChange={(on) => store.setOptions({ include_timestamps: on })}
          />
          <Switch
            checked={options.apply_dictionary}
            label={t("file.dictionary_short")}
            ariaLabel={t("file.dictionary_toggle")}
            disabled={busy}
            onChange={(on) => store.setOptions({ apply_dictionary: on })}
          />
        </div>

        <div className="shrink-0">
          {busy ? (
            <Button
              variant="danger"
              size="sm"
              onClick={() => void invokeAction(store.cancel)}
              disabled={status === "cancelling"}
            >
              {status === "cancelling"
                ? t("file.cancelling")
                : t("file.cancel_batch")}
            </Button>
          ) : (
            <Button
              variant={pendingCount > 0 ? "primary" : "secondary"}
              size="sm"
              onClick={() => void store.start()}
              disabled={pendingCount === 0 || picking || setupReason !== null}
            >
              {pendingCount > 0
                ? t("file.start_count", { count: pendingCount })
                : t("file.start")}
            </Button>
          )}
        </div>
      </div>

      {setupReason && <IssueNote text={setupReason} />}

      {!busy && cancelled && (
        <p role="status" className="text-xs text-vx-text-secondary">
          {t("file.cancelled")}
        </p>
      )}

      {items.length === 0 ? (
        <div
          data-testid="file-dropzone"
          className={`bg-vx-bg-surface border border-dashed rounded-[12px] py-8 sm:py-12 px-4 sm:px-6 flex flex-col items-center justify-center gap-3 text-center transition-colors ${
            isDragging
              ? "border-vx-accent-ember bg-vx-accent-ember-soft/40"
              : "border-vx-border-default"
          }`}
        >
          <Upload className="h-7 w-7 text-vx-text-muted" />
          <div className="flex flex-col gap-1">
            <p className="text-sm font-medium text-vx-text-primary">
              {t("file.drop_empty_title")}
            </p>
            <p className="text-xs text-vx-text-muted">
              {t("file.limits_compact")}
            </p>
          </div>
          <Button
            variant="primary"
            size="md"
            onClick={() => void invokeAction(store.pick)}
            disabled={busy || picking}
          >
            {picking ? t("file.picking") : t("file.choose_btn")}
          </Button>
        </div>
      ) : (
        <div className="flex flex-col gap-3">
          <ul aria-label={t("file.queue_label")} className="flex flex-col gap-2">
            {items.map((item) => (
              <FileQueueItem
                key={item.path}
                item={item}
                locked={busy}
                exporting={exporting}
                defaultOpen={items.length === 1}
                onRemove={store.remove}
                onRetry={(path) => void store.retry(path)}
                onExport={(path) => handleExport([path])}
              />
            ))}
          </ul>

          {!busy && items.length < MAX_BATCH_FILES && (
            <div
              data-testid="file-dropzone"
              className={`border border-dashed rounded-[8px] px-4 py-3 text-center text-xs transition-colors ${
                isDragging
                  ? "border-vx-accent-ember bg-vx-accent-ember-soft/40 text-vx-text-primary"
                  : "border-vx-border-default text-vx-text-muted"
              }`}
            >
              {t("file.drop_more_hint")}
            </div>
          )}

          {finishedPaths.length > 0 && (
            <div className="bg-vx-bg-surface border border-vx-border-subtle rounded-[10px] px-3.5 py-2.5 flex flex-wrap items-center justify-between gap-3">
              <span className="text-xs font-medium text-vx-text-secondary">
                {t("file.batch_export_format")}
              </span>
              <div className="flex flex-wrap items-center gap-2.5">
                <div className="relative has-[:disabled]:opacity-50">
                  <select
                    aria-label={t("file.export_format")}
                    value={exportFormat}
                    onChange={(e) =>
                      store.setExportFormat(
                        pickOption(ALL_EXPORT_FORMATS, e.target.value, "txt"),
                      )
                    }
                    className="w-auto max-w-full appearance-none rounded-[8px] bg-vx-bg-subtle border border-vx-border-default px-3 py-1.5 pr-9 text-xs leading-[18px] text-vx-text-primary transition-[border-color,box-shadow] duration-[120ms] ease-[var(--ease-vx-out)] focus:outline-none focus:border-vx-accent-ember focus:ring-1 focus:ring-vx-accent-ember disabled:cursor-not-allowed"
                  >
                    <optgroup
                      label={t("file.export_group_documents")}
                      className="bg-vx-bg-surface text-vx-text-primary"
                    >
                      {EXPORT_DOCUMENT_FORMATS.map((fmt) => (
                        <option
                          key={fmt.value}
                          value={fmt.value}
                          className="bg-vx-bg-surface text-vx-text-primary"
                        >
                          {t(fmt.labelKey)}
                        </option>
                      ))}
                    </optgroup>
                    <optgroup
                      label={t("file.export_group_subtitles")}
                      className="bg-vx-bg-surface text-vx-text-primary"
                    >
                      {EXPORT_SUBTITLE_FORMATS.map((fmt) => (
                        <option
                          key={fmt.value}
                          value={fmt.value}
                          className="bg-vx-bg-surface text-vx-text-primary"
                        >
                          {t(fmt.labelKey)}
                        </option>
                      ))}
                    </optgroup>
                  </select>
                  <ChevronDown className="pointer-events-none absolute right-3 top-1/2 h-4 w-4 -translate-y-1/2 text-vx-text-muted" />
                </div>
                {showIncludeTimestampsToggle && (
                  <Switch
                    checked={exportIncludeTimestamps}
                    label={t("file.export_include_timestamps")}
                    ariaLabel={t("file.export_include_timestamps")}
                    disabled={exporting}
                    onChange={store.setExportIncludeTimestamps}
                  />
                )}
                <Button
                  variant="primary"
                  size="sm"
                  onClick={() => handleExport(finishedPaths)}
                  disabled={exporting}
                >
                  {t("file.export_all", { count: finishedPaths.length })}
                </Button>
              </div>
              {showSegmentsUnavailableNote && (
                <p role="status" className="w-full text-xs text-vx-text-secondary">
                  {t("file.export_segments_unavailable")}
                </p>
              )}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
