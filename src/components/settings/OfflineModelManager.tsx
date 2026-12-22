import {
  type ReactNode,
  useEffect,
  useRef,
  useState,
} from "react";
import {
  AlertTriangle,
  ChevronRight,
  Download,
  HardDrive,
  Info,
  Loader2,
  RotateCcw,
  Square,
  Trash2,
} from "lucide-react";

import { type Translate, useT } from "../../lib/i18n";
import { invokeAction } from "../../lib/invokeAction";
import { usePlatform } from "../../lib/usePlatform";
import {
  type ActiveOfflineDownload,
  type OfflineActionError,
  useOfflineStore,
} from "../../stores/offlineStore";
import { useSettingsStore } from "../../stores/settingsStore";
import type {
  OfflineAccelerator,
  OfflineCatalogStatus,
  OfflineItemKind,
  OfflineModelInfo,
  OfflineRuntimeInfo,
} from "../../types/app";
import { Button } from "../ui/Button";
import { IconButton } from "../ui/IconButton";
import { Select } from "../ui/Select";
import { StatusBadge } from "../ui/StatusBadge";
import { Switch } from "../ui/Switch";

export interface OfflineModelManagerProps {
  compact?: boolean;
  platform?: string;
  onReadyChange?: (ready: boolean) => void;
  byoChildren?: ReactNode;
}

const COMPACT_MODEL_IDS = new Set(["tiny", "base", "large-v3-turbo-q5_0"]);
const BEST_ACCURACY_MODEL_IDS = new Set([
  "large-v3-turbo-q5_0",
  "large-v3-turbo-q8_0",
]);
const IDLE_UNLOAD_OPTIONS_MINUTES = [0, 5, 15, 30, 60] as const;
const DEFAULT_IDLE_UNLOAD_MINUTES = 15;
const BYTES_PER_KB = 1024;
const BYTES_PER_MB = 1024 * 1024;
const BYTES_PER_GB = 1024 * 1024 * 1024;

function formatBytes(bytes: number): string {
  if (bytes <= 0) return "0 MB";
  if (bytes >= BYTES_PER_GB) {
    return `${(bytes / BYTES_PER_GB).toFixed(1)} GB`;
  }
  if (bytes >= BYTES_PER_MB) {
    const mb = bytes / BYTES_PER_MB;
    return `${mb >= 100 ? Math.round(mb) : mb.toFixed(1)} MB`;
  }
  return `${Math.max(1, Math.round(bytes / BYTES_PER_KB))} KB`;
}

function formatRam(ramMb: number): string {
  if (ramMb >= 1024) {
    return `${(ramMb / 1024).toFixed(1)} GB`;
  }
  return `${ramMb} MB`;
}

function formatSpeed(speedBps: number): string {
  if (speedBps <= 0) return "0 MB/s";
  return `${formatBytes(speedBps)}/s`;
}

function getPercent(downloadedBytes: number, totalBytes: number): number {
  if (totalBytes <= 0 || downloadedBytes <= 0) return 0;
  return Math.min(100, Math.round((downloadedBytes / totalBytes) * 100));
}

function getPlatformAccelerators(platform: string): OfflineAccelerator[] {
  const normalized = platform.toLowerCase();
  if (normalized === "macos" || normalized === "darwin") {
    return ["metal", "cpu"];
  }
  if (normalized === "linux") {
    return ["cpu", "vulkan"];
  }
  return ["cpu", "cuda", "vulkan"];
}

function isMacPlatform(platform: string): boolean {
  const normalized = platform.toLowerCase();
  return normalized === "macos" || normalized === "darwin";
}

function pickDefaultAccelerator(
  catalog: OfflineCatalogStatus | null,
  accelerators: OfflineAccelerator[],
): OfflineAccelerator {
  if (catalog) {
    const activeRuntime = catalog.runtimes.find(
      (r) => r.id === catalog.active_runtime_id && r.installed && r.available_for_platform,
    );
    if (activeRuntime && accelerators.includes(activeRuntime.accelerator)) {
      return activeRuntime.accelerator;
    }
    const available = accelerators.find((acc) =>
      catalog.runtimes.some((r) => r.available_for_platform && r.accelerator === acc),
    );
    if (available) return available;
  }
  return accelerators[0];
}

function isDownloadActive(download: ActiveOfflineDownload | null): boolean {
  return (
    download !== null &&
    (download.status === "downloading" ||
      download.status === "verifying" ||
      download.status === "extracting")
  );
}

function isItemDownloading(
  download: ActiveOfflineDownload | null,
  kind: OfflineItemKind,
  id: string,
): boolean {
  return (
    isDownloadActive(download) &&
    download !== null &&
    download.kind === kind &&
    download.itemId === id
  );
}

function resolveActionErrorMessage(
  t: Translate,
  error: OfflineActionError,
): string {
  switch (error.code) {
    case "DiskSpaceLow":
      return t("offline.error.disk_space_low");
    case "ChecksumMismatch":
      return t("offline.error.checksum_mismatch");
    case "NetworkError":
      return t("offline.error.network");
    default:
      return t("offline.error.generic", { reason: error.message });
  }
}

function getModelDescription(t: Translate, modelId: string): string {
  const key = `offline.models.desc.${modelId}`;
  const value = t(key);
  return value === key ? "" : value;
}

interface DownloadProgressBlockProps {
  t: Translate;
  download: ActiveOfflineDownload;
  cancelling: boolean;
  onCancel: () => void;
}

function DownloadProgressBlock({
  t,
  download,
  cancelling,
  onCancel,
}: DownloadProgressBlockProps) {
  const percent = getPercent(download.downloadedBytes, download.totalBytes);
  const isPostDownload =
    download.status === "verifying" || download.status === "extracting";
  const fillClass = isPostDownload
    ? "bg-vx-semantic-warning"
    : "bg-vx-accent-ember";
  const phaseLabel =
    download.status === "verifying"
      ? t("offline.progress.verifying")
      : download.status === "extracting"
        ? t("offline.progress.extracting")
        : t("offline.progress.downloading");

  return (
    <div className="flex flex-col gap-2" role="status" aria-live="polite">
      <div className="h-1.5 w-full overflow-hidden rounded-full bg-vx-bg-elevated">
        <div
          className={`h-full rounded-full transition-[width] duration-[180ms] ease-[var(--ease-vx-out)] motion-reduce:transition-none ${fillClass}`}
          style={{ width: `${isPostDownload ? 100 : percent}%` }}
        />
      </div>
      <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-vx-text-secondary">
        {isPostDownload ? (
          <span className="inline-flex items-center gap-1.5 text-vx-semantic-warning">
            <Loader2
              className="h-3.5 w-3.5 shrink-0 animate-spin motion-reduce:animate-none"
              aria-hidden="true"
            />
            {phaseLabel}
          </span>
        ) : (
          <span className="font-mono tabular-nums">
            {percent}% - {formatBytes(download.downloadedBytes)} /{" "}
            {formatBytes(download.totalBytes)}
            {download.speedBps > 0 ? ` - ${formatSpeed(download.speedBps)}` : ""}
          </span>
        )}
        <Button
          variant="ghost"
          size="sm"
          disabled={cancelling}
          onClick={onCancel}
        >
          {cancelling
            ? t("offline.models.cancelling_btn")
            : t("offline.models.cancel_btn")}
        </Button>
      </div>
    </div>
  );
}

interface InlineActionErrorProps {
  t: Translate;
  error: OfflineActionError;
  retryDisabled: boolean;
  onRetry: () => void;
  onDismiss: () => void;
}

function InlineActionError({
  t,
  error,
  retryDisabled,
  onRetry,
  onDismiss,
}: InlineActionErrorProps) {
  return (
    <div
      role="alert"
      className="flex flex-wrap items-center justify-between gap-2 rounded-[8px] border border-vx-semantic-error/40 bg-vx-semantic-error-soft px-3 py-2 text-xs text-vx-semantic-error"
    >
      <span className="inline-flex min-w-0 flex-1 items-start gap-2">
        <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
        <span className="min-w-0 break-words">
          {resolveActionErrorMessage(t, error)}
        </span>
      </span>
      <div className="flex shrink-0 items-center gap-1.5">
        <Button
          variant="secondary"
          size="sm"
          disabled={retryDisabled}
          onClick={onRetry}
        >
          {t("offline.error.retry_btn")}
        </Button>
        <Button variant="ghost" size="sm" onClick={onDismiss}>
          {t("offline.models.cancel_delete_btn")}
        </Button>
      </div>
    </div>
  );
}

interface ConfirmDeleteInlineProps {
  t: Translate;
  freedBytes: number;
  confirmLabel: string;
  busy: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

function ConfirmDeleteInline({
  t,
  freedBytes,
  confirmLabel,
  busy,
  onConfirm,
  onCancel,
}: ConfirmDeleteInlineProps) {
  return (
    <div className="flex flex-wrap items-center gap-2">
      {freedBytes > 0 && (
        <span className="font-mono text-xs tabular-nums text-vx-text-secondary">
          {t("offline.models.free_disk_hint", { size: formatBytes(freedBytes) })}
        </span>
      )}
      <Button
        variant="danger"
        size="sm"
        disabled={busy}
        onClick={onConfirm}
      >
        {confirmLabel}
      </Button>
      <Button
        variant="ghost"
        size="sm"
        disabled={busy}
        onClick={onCancel}
      >
        {t("offline.models.cancel_delete_btn")}
      </Button>
    </div>
  );
}

interface RuntimeStatusBarProps {
  t: Translate;
  catalog: OfflineCatalogStatus | null;
  activeDownload: ActiveOfflineDownload | null;
  idleMinutes: number;
  stoppingServer: boolean;
  onIdleMinutesChange: (minutes: number) => void;
  onStopServer: () => void;
}

function RuntimeStatusBar({
  t,
  catalog,
  activeDownload,
  idleMinutes,
  stoppingServer,
  onIdleMinutesChange,
  onStopServer,
}: RuntimeStatusBarProps) {
  const idleOptions = IDLE_UNLOAD_OPTIONS_MINUTES.map((minutes) => ({
    value: String(minutes),
    label:
      minutes === 0
        ? t("offline.runtime.idle_never")
        : t("offline.runtime.idle_minutes", { minutes }),
  }));

  const runtimeDownloading =
    activeDownload !== null &&
    isDownloadActive(activeDownload) &&
    activeDownload.kind === "runtime";

  const renderBadge = () => {
    if (catalog?.server_running && catalog.server_port) {
      return (
        <StatusBadge tone="success">
          <span>{t("offline.runtime.status_warm")}</span>
          <span className="font-mono tabular-nums text-vx-text-secondary">
            - {t("offline.runtime.port_label", { port: catalog.server_port })}
          </span>
        </StatusBadge>
      );
    }
    if (runtimeDownloading && activeDownload) {
      const label =
        activeDownload.status === "verifying"
          ? t("offline.progress.verifying")
          : activeDownload.status === "extracting"
            ? t("offline.progress.extracting")
            : t("offline.progress.downloading");
      return <StatusBadge tone="ember" label={label} />;
    }
    const hasInstalledRuntime = Boolean(
      catalog?.runtimes.some((r) => r.installed),
    );
    if (catalog?.active_runtime_id || hasInstalledRuntime) {
      return (
        <StatusBadge
          tone="neutral"
          label={t("offline.runtime.status_stopped")}
        />
      );
    }
    return (
      <StatusBadge
        tone="neutral"
        label={t("offline.runtime.status_not_installed")}
      />
    );
  };

  return (
    <div className="flex flex-wrap items-center justify-between gap-2.5 rounded-[10px] border border-vx-border-subtle bg-vx-bg-subtle px-3.5 py-2.5">
      <div className="flex min-w-0 items-center gap-2">{renderBadge()}</div>
      <div className="flex flex-wrap items-center gap-2">
        <div className="flex items-center gap-2">
          <span className="text-xs text-vx-text-secondary">
            {t("offline.runtime.idle_unload_label")}
          </span>
          <Select
            aria-label={t("offline.runtime.idle_unload_label")}
            value={String(idleMinutes)}
            options={idleOptions}
            className="min-w-[96px] py-1.5 text-xs"
            onChange={(e) => onIdleMinutesChange(Number(e.target.value))}
          />
        </div>
        {catalog?.server_running && (
          <Button
            variant="secondary"
            size="sm"
            disabled={stoppingServer}
            onClick={onStopServer}
          >
            <Square className="h-3 w-3 shrink-0" aria-hidden="true" />
            {stoppingServer
              ? t("offline.runtime.stopping_server")
              : t("offline.runtime.stop_server")}
          </Button>
        )}
      </div>
    </div>
  );
}

interface RuntimeRowProps {
  t: Translate;
  runtime: OfflineRuntimeInfo | null;
  hostPlatform: string;
  activeDownload: ActiveOfflineDownload | null;
  cancelling: boolean;
  busyItemKey: string | null;
  actionError: OfflineActionError | null;
  confirmDelete: boolean;
  onSetConfirmDelete: (open: boolean) => void;
  onDownload: (id: string) => void;
  onCancelDownload: () => void;
  onActivate: (id: string) => void;
  onDelete: (id: string) => void;
  onDismissError: () => void;
}

function RuntimeRow({
  t,
  runtime,
  hostPlatform,
  activeDownload,
  cancelling,
  busyItemKey,
  actionError,
  confirmDelete,
  onSetConfirmDelete,
  onDownload,
  onCancelDownload,
  onActivate,
  onDelete,
  onDismissError,
}: RuntimeRowProps) {
  if (!runtime) {
    return (
      <div
        role="status"
        className="flex items-start gap-2 rounded-[10px] border border-vx-border-subtle bg-vx-bg-subtle px-3.5 py-3 text-xs text-vx-text-secondary"
      >
        <Info className="mt-0.5 h-3.5 w-3.5 shrink-0 text-vx-text-muted" aria-hidden="true" />
        <div className="flex min-w-0 flex-col gap-1">
          <p>{t("offline.runtime.unavailable_guidance")}</p>
          {isMacPlatform(hostPlatform) && (
            <p>{t("offline.runtime.unavailable_homebrew")}</p>
          )}
        </div>
      </div>
    );
  }

  const lockedByOther = isDownloadActive(activeDownload) &&
    !isItemDownloading(activeDownload, "runtime", runtime.id);
  const downloadingThis = isItemDownloading(activeDownload, "runtime", runtime.id);
  const busyThis = busyItemKey === `runtime:${runtime.id}`;
  const matchingError =
    actionError && actionError.kind === "runtime" && actionError.itemId === runtime.id
      ? actionError
      : null;
  const partialPercent = getPercent(runtime.partial_bytes, runtime.size_bytes);

  return (
    <div
      className={`flex flex-col gap-2 rounded-[10px] border px-3.5 py-3 ${
        runtime.active
          ? "border-vx-accent-ember bg-vx-bg-surface"
          : "border-vx-border-subtle bg-vx-bg-surface"
      }`}
    >
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <div className="flex flex-wrap items-center gap-2">
            <HardDrive
              className="h-3.5 w-3.5 shrink-0 text-vx-text-muted"
              aria-hidden="true"
            />
            <span className="truncate text-sm font-medium text-vx-text-primary">
              {runtime.name}
            </span>
            <StatusBadge tone="neutral" label={runtime.version} />
            {runtime.active && (
              <StatusBadge
                tone="success"
                label={t("offline.runtime.active_badge")}
              />
            )}
            {!runtime.active && runtime.installed && (
              <StatusBadge
                tone="neutral"
                label={t("offline.runtime.installed_badge")}
              />
            )}
          </div>
          <p className="font-mono text-xs tabular-nums text-vx-text-secondary">
            {formatBytes(runtime.size_bytes)}
          </p>
          {!runtime.installed && runtime.partial_bytes === 0 && !downloadingThis && (
            <p className="text-xs text-vx-text-secondary">
              {t("offline.runtime.not_installed_hint")}
            </p>
          )}
        </div>

        {!downloadingThis && (
          <div className="flex shrink-0 flex-wrap items-center gap-2">
            {confirmDelete ? (
              <ConfirmDeleteInline
                t={t}
                freedBytes={runtime.installed ? runtime.size_bytes : runtime.partial_bytes}
                confirmLabel={t("offline.runtime.confirm_delete")}
                busy={busyThis}
                onConfirm={() => {
                  onSetConfirmDelete(false);
                  onDelete(runtime.id);
                }}
                onCancel={() => onSetConfirmDelete(false)}
              />
            ) : runtime.installed ? (
              <>
                {!runtime.active && (
                  <Button
                    variant="secondary"
                    size="sm"
                    disabled={busyThis || lockedByOther}
                    onClick={() => onActivate(runtime.id)}
                  >
                    {t("offline.runtime.activate_btn")}
                  </Button>
                )}
                <IconButton
                  icon={<Trash2 className="h-3.5 w-3.5" aria-hidden="true" />}
                  label={t("offline.runtime.delete_btn")}
                  tone="ghost"
                  disabled={busyThis || isDownloadActive(activeDownload)}
                  onClick={() => onSetConfirmDelete(true)}
                />
              </>
            ) : runtime.partial_bytes > 0 ? (
              <>
                <Button
                  variant="primary"
                  size="sm"
                  disabled={lockedByOther || busyThis}
                  onClick={() => onDownload(runtime.id)}
                >
                  <RotateCcw className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                  {t("offline.models.resume_btn")} ({partialPercent}%)
                </Button>
                <Button
                  variant="ghost"
                  size="sm"
                  disabled={lockedByOther || busyThis}
                  onClick={() => onDelete(runtime.id)}
                >
                  {t("offline.models.discard_btn")}
                </Button>
              </>
            ) : (
              <Button
                variant="primary"
                size="sm"
                disabled={lockedByOther || busyThis}
                onClick={() => onDownload(runtime.id)}
              >
                <Download className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                {t("offline.runtime.install_btn")}
              </Button>
            )}
          </div>
        )}
      </div>

      {downloadingThis && activeDownload && (
        <DownloadProgressBlock
          t={t}
          download={activeDownload}
          cancelling={cancelling}
          onCancel={onCancelDownload}
        />
      )}

      {matchingError && (
        <InlineActionError
          t={t}
          error={matchingError}
          retryDisabled={lockedByOther || downloadingThis}
          onRetry={() => onDownload(runtime.id)}
          onDismiss={onDismissError}
        />
      )}
    </div>
  );
}

interface ModelCardProps {
  t: Translate;
  model: OfflineModelInfo;
  activeDownload: ActiveOfflineDownload | null;
  cancelling: boolean;
  busyItemKey: string | null;
  actionError: OfflineActionError | null;
  confirmDelete: boolean;
  onSetConfirmDelete: (open: boolean) => void;
  onDownload: (id: string) => void;
  onCancelDownload: () => void;
  onActivate: (id: string) => void;
  onDelete: (id: string) => void;
  onDismissError: () => void;
}

function ModelCard({
  t,
  model,
  activeDownload,
  cancelling,
  busyItemKey,
  actionError,
  confirmDelete,
  onSetConfirmDelete,
  onDownload,
  onCancelDownload,
  onActivate,
  onDelete,
  onDismissError,
}: ModelCardProps) {
  const downloadingThis = isItemDownloading(activeDownload, "model", model.id);
  const lockedByOther = isDownloadActive(activeDownload) && !downloadingThis;
  const busyThis = busyItemKey === `model:${model.id}`;
  const matchingError =
    actionError && actionError.kind === "model" && actionError.itemId === model.id
      ? actionError
      : null;
  const partialPercent = getPercent(model.partial_bytes, model.size_bytes);
  const description = getModelDescription(t, model.id);

  return (
    <div
      className={`flex flex-col gap-2 rounded-[10px] border px-3.5 py-3 ${
        model.active
          ? "border-vx-accent-ember bg-vx-bg-surface"
          : "border-vx-border-subtle bg-vx-bg-surface"
      }`}
    >
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="text-sm font-medium text-vx-text-primary">
              {model.name}
            </span>
            {model.recommended && (
              <StatusBadge
                tone="ember"
                label={t("offline.models.recommended_badge")}
              />
            )}
            {BEST_ACCURACY_MODEL_IDS.has(model.id) && (
              <StatusBadge
                tone="neutral"
                label={t("offline.models.best_accuracy_badge")}
              />
            )}
            <StatusBadge tone="neutral" label={model.quantization} />
          </div>
          <p className="font-mono text-xs tabular-nums text-vx-text-secondary">
            {formatBytes(model.size_bytes)} -{" "}
            {t("offline.models.ram_estimate", { ram: formatRam(model.ram_mb) })}
          </p>
          {description && (
            <p className="text-xs text-vx-text-secondary">{description}</p>
          )}
        </div>

        {!downloadingThis && (
          <div className="flex shrink-0 flex-wrap items-center gap-2">
            {confirmDelete ? (
              <ConfirmDeleteInline
                t={t}
                freedBytes={model.installed ? model.size_bytes : model.partial_bytes}
                confirmLabel={t("offline.models.confirm_delete")}
                busy={busyThis}
                onConfirm={() => {
                  onSetConfirmDelete(false);
                  onDelete(model.id);
                }}
                onCancel={() => onSetConfirmDelete(false)}
              />
            ) : model.installed ? (
              <>
                {model.active ? (
                  <StatusBadge
                    tone="success"
                    label={t("offline.models.active_badge")}
                  />
                ) : (
                  <Button
                    variant="secondary"
                    size="sm"
                    disabled={busyThis || lockedByOther}
                    onClick={() => onActivate(model.id)}
                  >
                    {t("offline.models.activate_btn")}
                  </Button>
                )}
                <IconButton
                  icon={<Trash2 className="h-3.5 w-3.5" aria-hidden="true" />}
                  label={`${t("offline.models.delete_btn")} ${model.name}`}
                  tone="ghost"
                  disabled={busyThis || isDownloadActive(activeDownload)}
                  onClick={() => onSetConfirmDelete(true)}
                />
              </>
            ) : model.partial_bytes > 0 ? (
              <>
                <Button
                  variant="primary"
                  size="sm"
                  disabled={lockedByOther || busyThis}
                  onClick={() => onDownload(model.id)}
                >
                  <RotateCcw className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                  {t("offline.models.resume_btn")} ({partialPercent}%)
                </Button>
                <Button
                  variant="ghost"
                  size="sm"
                  disabled={lockedByOther || busyThis}
                  onClick={() => onDelete(model.id)}
                >
                  {t("offline.models.discard_btn")}
                </Button>
              </>
            ) : (
              <Button
                variant="secondary"
                size="sm"
                disabled={lockedByOther || busyThis}
                onClick={() => onDownload(model.id)}
              >
                <Download className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                {t("offline.models.download_btn")}
              </Button>
            )}
          </div>
        )}
      </div>

      {downloadingThis && activeDownload && (
        <DownloadProgressBlock
          t={t}
          download={activeDownload}
          cancelling={cancelling}
          onCancel={onCancelDownload}
        />
      )}

      {matchingError && (
        <InlineActionError
          t={t}
          error={matchingError}
          retryDisabled={lockedByOther || downloadingThis}
          onRetry={() => onDownload(model.id)}
          onDismiss={onDismissError}
        />
      )}
    </div>
  );
}

export function OfflineModelManager({
  compact = false,
  platform,
  onReadyChange,
  byoChildren,
}: OfflineModelManagerProps) {
  const t = useT();
  const detectedPlatform = usePlatform();
  const hostPlatform = platform ?? detectedPlatform;
  const accelerators = getPlatformAccelerators(hostPlatform);

  const catalog = useOfflineStore((s) => s.catalog);
  const loading = useOfflineStore((s) => s.loading);
  const error = useOfflineStore((s) => s.error);
  const activeDownload = useOfflineStore((s) => s.activeDownload);
  const cancelling = useOfflineStore((s) => s.cancelling);
  const busyItemKey = useOfflineStore((s) => s.busyItemKey);
  const actionError = useOfflineStore((s) => s.actionError);
  const loadCatalog = useOfflineStore((s) => s.loadCatalog);
  const subscribeProgress = useOfflineStore((s) => s.subscribeProgress);
  const downloadItem = useOfflineStore((s) => s.downloadItem);
  const cancelDownload = useOfflineStore((s) => s.cancelDownload);
  const activateItem = useOfflineStore((s) => s.activateItem);
  const deleteItem = useOfflineStore((s) => s.deleteItem);
  const stopServer = useOfflineStore((s) => s.stopServer);
  const clearActionError = useOfflineStore((s) => s.clearActionError);

  const settings = useSettingsStore((s) => s.settings);
  const updateSetting = useSettingsStore((s) => s.update);

  const [selectedAccelerator, setSelectedAccelerator] =
    useState<OfflineAccelerator>(() =>
      pickDefaultAccelerator(catalog, accelerators),
    );
  const userPickedAcceleratorRef = useRef(false);
  const [confirmDeleteKey, setConfirmDeleteKey] = useState<string | null>(null);
  const [stoppingServer, setStoppingServer] = useState(false);

  useEffect(() => {
    void loadCatalog();
    let active = true;
    let cleanup: (() => void) | null = null;
    void subscribeProgress().then((stop) => {
      if (active) {
        cleanup = stop;
      } else {
        stop();
      }
    });
    return () => {
      active = false;
      cleanup?.();
    };
  }, [loadCatalog, subscribeProgress]);

  useEffect(() => {
    if (!userPickedAcceleratorRef.current) {
      setSelectedAccelerator(pickDefaultAccelerator(catalog, accelerators));
    } else if (!accelerators.includes(selectedAccelerator)) {
      userPickedAcceleratorRef.current = false;
      setSelectedAccelerator(pickDefaultAccelerator(catalog, accelerators));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [catalog, hostPlatform]);

  const ready =
    (settings.whisper_cpp_mode ?? catalog?.mode) === "managed_server" &&
    Boolean(catalog?.active_runtime_id) &&
    Boolean(catalog?.active_model_id);

  useEffect(() => {
    onReadyChange?.(ready);
  }, [ready, onReadyChange]);

  const idleMinutesRaw = settings.whisper_server_idle_unload_minutes;
  const idleMinutes =
    typeof idleMinutesRaw === "number" && Number.isFinite(idleMinutesRaw)
      ? idleMinutesRaw
      : DEFAULT_IDLE_UNLOAD_MINUTES;
  const byoEnabled =
    (settings.whisper_cpp_mode ?? catalog?.mode) === "byo_cli";

  const selectedRuntime =
    catalog?.runtimes.find(
      (r) => r.available_for_platform && r.accelerator === selectedAccelerator,
    ) ?? null;

  const visibleModels = (catalog?.models ?? []).filter((m) =>
    compact ? COMPACT_MODEL_IDS.has(m.id) : true,
  );

  const handleDownload = (kind: OfflineItemKind, id: string) => {
    void downloadItem(kind, id).catch(() => {
      // Handled inside useOfflineStore.actionError.
    });
  };

  const handleCancelDownload = () => {
    void invokeAction(() => cancelDownload());
  };

  const handleActivate = (kind: OfflineItemKind, id: string) => {
    void invokeAction(() => activateItem(kind, id));
  };

  const handleDelete = (kind: OfflineItemKind, id: string) => {
    void invokeAction(() => deleteItem(kind, id));
  };

  const handleStopServer = async () => {
    setStoppingServer(true);
    try {
      await invokeAction(() => stopServer());
    } finally {
      setStoppingServer(false);
    }
  };

  const handleByoToggle = (checked: boolean) => {
    void invokeAction(async () => {
      await updateSetting(
        "whisper_cpp_mode",
        checked ? "byo_cli" : "managed_server",
      );
      await loadCatalog();
    });
  };

  const byoSection = (
    <details className="group rounded-[10px] border border-vx-border-subtle bg-vx-bg-surface">
      <summary className="flex cursor-pointer list-none items-center gap-2 px-3.5 py-2.5 text-xs font-medium text-vx-text-secondary hover:text-vx-text-primary focus:outline-none focus-visible:ring-2 focus-visible:ring-vx-accent-ember rounded-[10px]">
        <ChevronRight
          className="h-3.5 w-3.5 shrink-0 transition-transform duration-[180ms] group-open:rotate-90 motion-reduce:transition-none"
          aria-hidden="true"
        />
        <span>{t("offline.byo.summary")}</span>
      </summary>
      <div className="flex flex-col gap-3 border-t border-vx-border-subtle px-3.5 py-3">
        <div className="flex flex-col gap-1">
          <Switch
            checked={byoEnabled}
            label={t("offline.byo.switch_label")}
            onChange={(checked) => void handleByoToggle(checked)}
          />
          <p className="text-xs text-vx-text-secondary">
            {t("offline.byo.switch_hint")}
          </p>
        </div>
        {byoChildren}
      </div>
    </details>
  );

  if (loading && !catalog) {
    return (
      <div className="flex min-w-0 flex-col gap-3">
        <div className="flex min-w-0 flex-col gap-3" aria-busy="true">
          {[0, 1, 2].map((index) => (
            <div
              key={index}
              className="h-[84px] rounded-[10px] border border-vx-border-subtle bg-vx-bg-elevated animate-pulse motion-reduce:animate-none"
            />
          ))}
        </div>
        {byoSection}
      </div>
    );
  }

  if (error && !catalog) {
    return (
      <div className="flex min-w-0 flex-col gap-3">
        <div
          role="alert"
          className="flex flex-wrap items-center justify-between gap-3 rounded-[10px] border border-vx-semantic-error/40 bg-vx-semantic-error-soft px-4 py-3 text-xs text-vx-semantic-error"
        >
          <span className="flex min-w-0 items-start gap-2">
            <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" aria-hidden="true" />
            <span className="min-w-0 break-words">
              {t("offline.error.load_failed")} ({error})
            </span>
          </span>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => void loadCatalog()}
          >
            {t("offline.error.retry_btn")}
          </Button>
        </div>
        {byoSection}
      </div>
    );
  }

  return (
    <div className="flex min-w-0 flex-col gap-4">
      <RuntimeStatusBar
        t={t}
        catalog={catalog}
        activeDownload={activeDownload}
        idleMinutes={idleMinutes}
        stoppingServer={stoppingServer}
        onIdleMinutesChange={(minutes) => {
          void invokeAction(() =>
            updateSetting("whisper_server_idle_unload_minutes", minutes),
          );
        }}
        onStopServer={() => void handleStopServer()}
      />

      {compact && (
        <p className="text-xs text-vx-text-secondary">
          {t("offline.onboarding.compact_hint")}
        </p>
      )}

      <section className="flex min-w-0 flex-col gap-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="text-[11px] font-medium uppercase tracking-[0.12em] text-vx-text-muted">
            {t("offline.runtime.section_title")}
          </h3>
          <div
            role="radiogroup"
            aria-label={t("offline.runtime.accelerator_label")}
            className="inline-flex flex-wrap items-center gap-1 rounded-[8px] border border-vx-border-subtle bg-vx-bg-subtle p-1"
          >
            {accelerators.map((acc) => {
              const selected = acc === selectedAccelerator;
              return (
                <button
                  key={acc}
                  type="button"
                  role="radio"
                  aria-checked={selected}
                  onClick={() => {
                    userPickedAcceleratorRef.current = true;
                    setSelectedAccelerator(acc);
                  }}
                  className={`rounded-[6px] border px-2.5 py-1 text-xs font-medium transition-colors duration-[120ms] focus:outline-none focus-visible:ring-2 focus-visible:ring-vx-accent-ember ${
                    selected
                      ? "border-vx-border-default bg-vx-bg-elevated text-vx-text-primary shadow-vx-subtle"
                      : "border-transparent text-vx-text-secondary hover:text-vx-text-primary"
                  }`}
                >
                  {t(`offline.runtime.accelerator.${acc}`)}
                </button>
              );
            })}
          </div>
        </div>

        <RuntimeRow
          t={t}
          runtime={selectedRuntime}
          hostPlatform={hostPlatform}
          activeDownload={activeDownload}
          cancelling={cancelling}
          busyItemKey={busyItemKey}
          actionError={actionError}
          confirmDelete={
            selectedRuntime !== null &&
            confirmDeleteKey === `runtime:${selectedRuntime.id}`
          }
          onSetConfirmDelete={(open) =>
            setConfirmDeleteKey(
              open && selectedRuntime ? `runtime:${selectedRuntime.id}` : null,
            )
          }
          onDownload={(id) => handleDownload("runtime", id)}
          onCancelDownload={handleCancelDownload}
          onActivate={(id) => handleActivate("runtime", id)}
          onDelete={(id) => handleDelete("runtime", id)}
          onDismissError={clearActionError}
        />
      </section>

      <section className="flex min-w-0 flex-col gap-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="text-[11px] font-medium uppercase tracking-[0.12em] text-vx-text-muted">
            {t("offline.models.section_title")}
          </h3>
          {compact && (
            <span className="text-xs text-vx-text-secondary">
              {t("offline.models.view_all_hint")}
            </span>
          )}
        </div>

        <div className="flex flex-col gap-2">
          {visibleModels.map((model) => (
            <ModelCard
              key={model.id}
              t={t}
              model={model}
              activeDownload={activeDownload}
              cancelling={cancelling}
              busyItemKey={busyItemKey}
              actionError={actionError}
              confirmDelete={confirmDeleteKey === `model:${model.id}`}
              onSetConfirmDelete={(open) =>
                setConfirmDeleteKey(open ? `model:${model.id}` : null)
              }
              onDownload={(id) => handleDownload("model", id)}
              onCancelDownload={handleCancelDownload}
              onActivate={(id) => handleActivate("model", id)}
              onDelete={(id) => handleDelete("model", id)}
              onDismissError={clearActionError}
            />
          ))}
        </div>
      </section>

      {byoSection}
    </div>
  );
}
