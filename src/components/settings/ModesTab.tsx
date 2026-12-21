import { useEffect, useRef, useState } from "react";
import {
  ChevronDown,
  Pencil,
  Plus,
  Sparkles,
  Trash2,
} from "lucide-react";

import { useT } from "../../lib/i18n";
import { invokeAction } from "../../lib/invokeAction";
import {
  formatCustomModeId,
  MODE_TEMPLATES,
  type ModeTemplate,
} from "../../lib/modeTemplates";
import { getBooleanSetting, getStringSetting } from "../../lib/settingsGuards";
import { formatTauriError } from "../../lib/tauri";
import { usePlatform } from "../../lib/usePlatform";
import { useCustomModesStore } from "../../stores/customModesStore";
import { useSettingsStore } from "../../stores/settingsStore";
import type { CustomMode } from "../../types/app";
import { Button } from "../ui/Button";
import { IconButton } from "../ui/IconButton";
import { LanguageSelect } from "../ui/LanguageSelect";
import { Select } from "../ui/Select";
import { StatusBadge } from "../ui/StatusBadge";
import { Switch } from "../ui/Switch";
import { toast } from "../ui/Toast";
import {
  CustomModeEditor,
  type CustomModeEditorInitial,
  CustomModeIcon,
} from "./CustomModeEditor";
import { SettingsGroup, SettingsHeader, SettingsRow } from "./SettingsLayout";

function TemplateMenu({
  onSelect,
  align = "right",
}: {
  onSelect: (template: ModeTemplate) => void;
  align?: "left" | "right";
}) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const containerRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!open) return;

    const handleMouseDown = (event: MouseEvent) => {
      if (
        containerRef.current &&
        event.target instanceof Node &&
        !containerRef.current.contains(event.target)
      ) {
        setOpen(false);
      }
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        setOpen(false);
        triggerRef.current?.focus();
      }
    };

    document.addEventListener("mousedown", handleMouseDown);
    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("mousedown", handleMouseDown);
      document.removeEventListener("keydown", handleKeyDown);
    };
  }, [open]);

  const positionClass =
    align === "left" ? "left-0 sm:left-0" : "left-0 sm:left-auto sm:right-0";

  return (
    <div ref={containerRef} className="relative">
      <Button
        ref={triggerRef}
        type="button"
        variant="secondary"
        size="sm"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((prev) => !prev)}
      >
        <Sparkles className="h-3.5 w-3.5" strokeWidth={1.75} aria-hidden="true" />
        <span>{t("settings.modes.from_template")}</span>
        <ChevronDown
          className={`h-3.5 w-3.5 transition-transform duration-[180ms] motion-reduce:transition-none ${
            open ? "rotate-180" : ""
          }`}
          strokeWidth={1.75}
          aria-hidden="true"
        />
      </Button>

      {open && (
        <div
          role="menu"
          aria-label={t("settings.modes.from_template")}
          className={`absolute ${positionClass} z-[60] mt-1.5 max-h-64 w-64 max-w-[calc(100vw-48px)] overflow-y-auto rounded-[10px] border border-vx-border-default bg-vx-bg-elevated p-1.5 shadow-vx-dock`}
        >
          {MODE_TEMPLATES.map((tpl) => (
            <button
              key={tpl.id}
              type="button"
              role="menuitem"
              onClick={() => {
                setOpen(false);
                onSelect(tpl);
              }}
              className="flex w-full items-start gap-2.5 rounded-[7px] px-2.5 py-2 text-left transition-colors hover:bg-vx-bg-subtle focus:outline-none focus-visible:ring-2 focus-visible:ring-vx-accent-ember"
            >
              <CustomModeIcon
                icon={tpl.icon}
                className="mt-0.5 h-4 w-4 shrink-0 text-vx-text-secondary"
              />
              <span className="min-w-0 flex-1">
                <span className="block text-[13px] font-medium leading-[18px] text-vx-text-primary">
                  {t(tpl.nameKey)}
                </span>
                <span className="block text-xs leading-4 text-vx-text-secondary">
                  {t(tpl.descriptionKey)}
                </span>
              </span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

function CustomModeRow({
  mode,
  isActive,
  confirmingDelete,
  deleting,
  onUse,
  onEdit,
  onRequestDelete,
  onCancelDelete,
  onConfirmDelete,
}: {
  mode: CustomMode;
  isActive: boolean;
  confirmingDelete: boolean;
  deleting: boolean;
  onUse: () => void;
  onEdit: () => void;
  onRequestDelete: () => void;
  onCancelDelete: () => void;
  onConfirmDelete: () => void;
}) {
  const t = useT();
  const langLabel = mode.default_language
    ? mode.default_language.toUpperCase()
    : t("settings.modes.lang_follow_global");

  return (
    <div className="flex flex-col gap-2.5 px-4 py-3">
      <div className="flex flex-col gap-2.5 sm:flex-row sm:items-start sm:justify-between sm:gap-3">
        <div className="flex min-w-0 flex-1 items-start gap-3">
          <div className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-[8px] border border-vx-border-subtle bg-vx-bg-subtle text-vx-text-secondary">
            <CustomModeIcon icon={mode.icon} className="h-4 w-4" />
          </div>
          <div className="min-w-0 flex-1 space-y-1">
            <div className="flex flex-wrap items-center gap-2">
              <span className="truncate text-sm font-medium text-vx-text-primary">
                {mode.name}
              </span>
              <StatusBadge tone="neutral" label={langLabel} />
            </div>
            <p className="line-clamp-1 text-xs text-vx-text-secondary">
              {mode.prompt}
            </p>
          </div>
        </div>

        <div className="flex shrink-0 flex-wrap items-center gap-1.5 sm:pt-0.5">
          {isActive ? (
            <StatusBadge
              tone="ember"
              label={t("settings.modes.active_badge")}
            />
          ) : (
            <Button
              type="button"
              variant="secondary"
              size="sm"
              onClick={onUse}
            >
              {t("settings.modes.use_btn")}
            </Button>
          )}
          <IconButton
            icon={<Pencil className="h-3.5 w-3.5" strokeWidth={1.75} />}
            label={t("settings.modes.edit_btn")}
            onClick={onEdit}
          />
          <IconButton
            icon={<Trash2 className="h-3.5 w-3.5" strokeWidth={1.75} />}
            label={t("settings.modes.delete_btn")}
            disabled={deleting}
            className="hover:text-vx-semantic-error"
            onClick={onRequestDelete}
          />
        </div>
      </div>

      {confirmingDelete && (
        <div className="flex flex-col gap-2 rounded-[8px] border border-vx-semantic-error/30 bg-vx-semantic-error-soft/40 px-3 py-2 sm:flex-row sm:items-center sm:justify-between">
          <p className="text-xs text-vx-text-secondary">
            {t("settings.modes.delete_warning")}
          </p>
          <div className="flex shrink-0 flex-wrap items-center gap-1.5">
            <Button
              type="button"
              variant="danger"
              size="sm"
              disabled={deleting}
              onClick={onConfirmDelete}
            >
              {t("settings.modes.confirm_delete")}
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              disabled={deleting}
              onClick={onCancelDelete}
            >
              {t("common.cancel")}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}

function CustomModesSkeleton() {
  return (
    <div aria-busy="true" className="divide-y divide-vx-divider">
      {[0, 1].map((idx) => (
        <div key={idx} className="flex h-[64px] items-center gap-3 px-4 py-3">
          <div className="h-8 w-8 shrink-0 animate-pulse rounded-[8px] bg-vx-bg-elevated motion-reduce:animate-none" />
          <div className="flex-1 space-y-2">
            <div className="h-3.5 w-36 animate-pulse rounded bg-vx-bg-elevated motion-reduce:animate-none" />
            <div className="h-3 w-3/4 animate-pulse rounded bg-vx-bg-elevated motion-reduce:animate-none" />
          </div>
        </div>
      ))}
    </div>
  );
}

export function ModesTab() {
  const t = useT();
  const platform = usePlatform();
  const commandModeSupported = platform !== "macos" && platform !== "linux";
  const settings = useSettingsStore((s) => s.settings);
  const update = useSettingsStore((s) => s.update);

  const modes = useCustomModesStore((s) => s.modes);
  const loading = useCustomModesStore((s) => s.loading);
  const loaded = useCustomModesStore((s) => s.loaded);
  const error = useCustomModesStore((s) => s.error);
  const load = useCustomModesStore((s) => s.load);
  const remove = useCustomModesStore((s) => s.remove);

  const [editorInitial, setEditorInitial] =
    useState<CustomModeEditorInitial | null>(null);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [deletingId, setDeletingId] = useState<string | null>(null);

  useEffect(() => {
    if (!loaded && !loading) {
      void load();
    }
  }, [loaded, loading, load]);

  const translationOn = getBooleanSetting(settings.translation_enabled, false);
  const rawMode = getStringSetting(settings.active_mode, "dictation");
  const activeMode = rawMode === "file" ? "dictation" : rawMode;

  const activeModeOptions = [
    { value: "dictation", label: t("settings.modes.dictation") },
    { value: "message", label: t("settings.modes.message") },
    { value: "email", label: t("settings.modes.email") },
    ...modes.map((mode) => ({
      value: formatCustomModeId(mode.id),
      label: mode.name,
    })),
  ];

  const openNewModeEditor = () => {
    setEditorInitial({
      name: "",
      icon: "sparkles",
      default_language: null,
      prompt: "",
    });
  };

  const openTemplateEditor = (tpl: ModeTemplate) => {
    setEditorInitial({
      name: t(tpl.nameKey),
      icon: tpl.icon,
      prompt: tpl.prompt,
      default_language: null,
      sampleText: tpl.sampleText,
    });
  };

  const openEditModeEditor = (mode: CustomMode) => {
    setEditorInitial({
      id: mode.id,
      name: mode.name,
      icon: mode.icon,
      default_language: mode.default_language ?? null,
      prompt: mode.prompt,
    });
  };

  const handleSaved = (saved: CustomMode, isEdit: boolean) => {
    setEditorInitial(null);
    toast(
      t(
        isEdit
          ? "settings.modes.toast_updated"
          : "settings.modes.toast_created",
        { name: saved.name },
      ),
      "success",
    );
  };

  const handleDelete = async (mode: CustomMode) => {
    setDeletingId(mode.id);
    try {
      await remove(mode.id);
      setConfirmDeleteId(null);
      toast(t("settings.modes.toast_deleted", { name: mode.name }), "success");
    } catch (err: unknown) {
      toast(
        t("settings.modes.error_delete_failed", {
          reason: formatTauriError(err),
        }),
        "error",
      );
    } finally {
      setDeletingId(null);
    }
  };

  const isEmpty = loaded && !loading && !error && modes.length === 0;

  return (
    <div>
      <SettingsHeader
        title={t("settings.modes.title")}
        description={t("settings.modes.desc")}
      />

      <SettingsGroup title={t("settings.modes.format_group")}>
        <SettingsRow
          label={t("settings.modes.active")}
          description={t("settings.modes.active_desc")}
        >
          <Select
            aria-label={t("settings.modes.active")}
            options={activeModeOptions}
            value={activeMode}
            onChange={(e) =>
              void invokeAction(() => update("active_mode", e.target.value))
            }
            className="w-full sm:w-44"
          />
        </SettingsRow>
      </SettingsGroup>

      <SettingsGroup title={t("settings.modes.custom_group")}>
        <div className="flex flex-col gap-2.5 px-4 py-3 sm:flex-row sm:items-center sm:justify-between sm:gap-3">
          <p className="min-w-0 text-xs text-vx-text-secondary">
            {t("settings.modes.custom_desc")}
          </p>
          {!isEmpty && (
            <div className="flex shrink-0 flex-wrap items-center gap-2">
              <TemplateMenu onSelect={openTemplateEditor} />
              <Button
                type="button"
                variant="primary"
                size="sm"
                onClick={openNewModeEditor}
              >
                <Plus className="h-3.5 w-3.5" strokeWidth={1.75} aria-hidden="true" />
                {t("settings.modes.new_mode")}
              </Button>
            </div>
          )}
        </div>

        {loading && !loaded && <CustomModesSkeleton />}

        {error && (
          <div
            role="alert"
            className="flex flex-col gap-2.5 px-4 py-3.5 sm:flex-row sm:items-center sm:justify-between"
          >
            <p className="min-w-0 font-mono text-xs text-vx-semantic-error">
              {error}
            </p>
            <Button
              type="button"
              variant="secondary"
              size="sm"
              onClick={() => void load()}
            >
              {t("error.retry")}
            </Button>
          </div>
        )}

        {isEmpty && (
          <div className="flex flex-col items-center gap-3 px-4 py-8 text-center">
            <div className="flex h-10 w-10 items-center justify-center rounded-[10px] border border-vx-border-subtle bg-vx-bg-subtle text-vx-text-secondary">
              <Sparkles className="h-4 w-4" strokeWidth={1.75} aria-hidden="true" />
            </div>
            <div className="max-w-sm space-y-1">
              <p className="text-sm font-medium text-vx-text-primary">
                {t("settings.modes.empty_title")}
              </p>
              <p className="text-xs text-vx-text-secondary">
                {t("settings.modes.empty_desc")}
              </p>
            </div>
            <div className="flex flex-wrap items-center justify-center gap-2 pt-1">
              <TemplateMenu onSelect={openTemplateEditor} align="left" />
              <Button
                type="button"
                variant="primary"
                size="sm"
                onClick={openNewModeEditor}
              >
                <Plus className="h-3.5 w-3.5" strokeWidth={1.75} aria-hidden="true" />
                {t("settings.modes.new_mode")}
              </Button>
            </div>
          </div>
        )}

        {modes.map((mode) => (
          <CustomModeRow
            key={mode.id}
            mode={mode}
            isActive={activeMode === formatCustomModeId(mode.id)}
            confirmingDelete={confirmDeleteId === mode.id}
            deleting={deletingId === mode.id}
            onUse={() =>
              void invokeAction(() =>
                update("active_mode", formatCustomModeId(mode.id)),
              )
            }
            onEdit={() => openEditModeEditor(mode)}
            onRequestDelete={() => setConfirmDeleteId(mode.id)}
            onCancelDelete={() => setConfirmDeleteId(null)}
            onConfirmDelete={() => void handleDelete(mode)}
          />
        ))}
      </SettingsGroup>

      <SettingsGroup title={t("settings.modes.trans_group")}>
        {commandModeSupported && (
          <SettingsRow
            label={t("settings.general.command")}
            description={t("settings.general.command.desc")}
          >
            <Switch
              checked={getBooleanSetting(settings.command_mode, false)}
              onChange={(v) =>
                void invokeAction(() => update("command_mode", v))
              }
              ariaLabel={t("settings.general.command")}
            />
          </SettingsRow>
        )}
        <SettingsRow
          label={t("settings.modes.trans_after")}
          description={t("settings.modes.trans_desc")}
        >
          <Switch
            checked={translationOn}
            onChange={(v) =>
              void invokeAction(() => update("translation_enabled", v))
            }
            ariaLabel={t("settings.modes.trans_after")}
          />
        </SettingsRow>
        <SettingsRow label={t("settings.modes.target")}>
          <LanguageSelect
            ariaLabel={t("settings.modes.target")}
            disabled={!translationOn}
            includeAuto={false}
            includeUniversal={false}
            value={getStringSetting(settings.translation_target, "en")}
            onChange={(nextTarget) =>
              void invokeAction(() => update("translation_target", nextTarget))
            }
            className="w-full sm:w-56"
          />
        </SettingsRow>
      </SettingsGroup>

      {editorInitial && (
        <CustomModeEditor
          initial={editorInitial}
          onClose={() => setEditorInitial(null)}
          onSaved={handleSaved}
        />
      )}
    </div>
  );
}
