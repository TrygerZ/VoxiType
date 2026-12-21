import {
  type FormEvent,
  type MouseEvent as ReactMouseEvent,
  type ReactElement,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import {
  Briefcase,
  Code2,
  FileText,
  Languages,
  List,
  Loader2,
  Mail,
  MessageSquare,
  Sparkles,
  X,
} from "lucide-react";

import { useT } from "../../lib/i18n";
import { getLanguageLabel, LANGUAGES } from "../../lib/languages";
import {
  CUSTOM_MODE_ICONS,
  type CustomModeIconId,
} from "../../lib/modeTemplates";
import { getStringSetting } from "../../lib/settingsGuards";
import { formatTauriError, testCustomModePrompt } from "../../lib/tauri";
import { useCustomModesStore } from "../../stores/customModesStore";
import { useSettingsStore } from "../../stores/settingsStore";
import type { CustomMode, CustomModeInput } from "../../types/app";
import { Button } from "../ui/Button";
import { IconButton } from "../ui/IconButton";
import { Input } from "../ui/Input";
import { Select } from "../ui/Select";

const MAX_NAME_LENGTH = 60;
const MAX_PROMPT_LENGTH = 2000;
const FOCUSABLE_SELECTOR =
  'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

const ICON_LABELS: Record<CustomModeIconId, string> = {
  sparkles: "Sparkles",
  "file-text": "Document",
  list: "List",
  code: "Code",
  mail: "Mail",
  languages: "Languages",
  "message-square": "Message",
  briefcase: "Briefcase",
};

function renderLucideIcon(icon: string, className: string): ReactElement {
  const props = { className, strokeWidth: 1.75, "aria-hidden": true as const };
  switch (icon) {
    case "file-text":
      return <FileText {...props} />;
    case "list":
      return <List {...props} />;
    case "code":
      return <Code2 {...props} />;
    case "mail":
      return <Mail {...props} />;
    case "languages":
      return <Languages {...props} />;
    case "message-square":
      return <MessageSquare {...props} />;
    case "briefcase":
      return <Briefcase {...props} />;
    default:
      return <Sparkles {...props} />;
  }
}

export function CustomModeIcon({
  icon,
  className = "h-4 w-4",
}: {
  icon: string;
  className?: string;
}): ReactElement {
  return renderLucideIcon(icon, className);
}

export interface CustomModeEditorInitial {
  id?: string;
  name: string;
  icon: string;
  default_language?: string | null;
  prompt: string;
  sampleText?: string;
}

export interface CustomModeEditorProps {
  initial: CustomModeEditorInitial;
  onClose: () => void;
  onSaved: (mode: CustomMode, isEdit: boolean) => void;
}

function getFocusableElements(container: HTMLElement): HTMLElement[] {
  return Array.from(container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR));
}

function trapTabFocus(
  event: KeyboardEvent,
  container: HTMLElement,
): void {
  const focusable = getFocusableElements(container);
  if (focusable.length === 0) return;

  const first = focusable[0];
  const last = focusable[focusable.length - 1];
  const active = document.activeElement;

  if (event.shiftKey) {
    if (active === first || !container.contains(active)) {
      event.preventDefault();
      last.focus();
    }
    return;
  }

  if (active === last || !container.contains(active)) {
    event.preventDefault();
    first.focus();
  }
}

function useModalFocus(
  initialFocusRef: React.RefObject<HTMLInputElement | null>,
): void {
  useEffect(() => {
    const previouslyFocused =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    initialFocusRef.current?.focus();

    return () => {
      if (previouslyFocused?.isConnected) {
        previouslyFocused.focus();
      }
    };
  }, [initialFocusRef]);
}

export function CustomModeEditor({
  initial,
  onClose,
  onSaved,
}: CustomModeEditorProps): ReactElement {
  const t = useT();
  const isEdit = Boolean(initial.id);
  const settings = useSettingsStore((s) => s.settings);
  const createMode = useCustomModesStore((s) => s.create);
  const updateMode = useCustomModesStore((s) => s.update);

  const titleId = useId();
  const nameErrorId = useId();
  const iconLabelId = useId();
  const promptId = useId();
  const promptErrorId = useId();
  const sampleId = useId();

  const dialogRef = useRef<HTMLDivElement>(null);
  const nameInputRef = useRef<HTMLInputElement>(null);

  const [name, setName] = useState(initial.name);
  const [icon, setIcon] = useState(initial.icon || "sparkles");
  const [language, setLanguage] = useState(initial.default_language ?? "");
  const [prompt, setPrompt] = useState(initial.prompt);
  const [sampleText, setSampleText] = useState(initial.sampleText ?? "");

  const [nameError, setNameError] = useState<string | null>(null);
  const [promptError, setPromptError] = useState<string | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  const [testing, setTesting] = useState(false);
  const [testOutput, setTestOutput] = useState<string | null>(null);
  const [testError, setTestError] = useState<string | null>(null);

  useModalFocus(nameInputRef);

  const languageOptions = [
    { value: "", label: t("settings.modes.lang_follow_global") },
    ...LANGUAGES.map((entry) => ({
      value: entry.code,
      label: getLanguageLabel(entry.code),
    })),
  ];

  const validateName = (value: string): string | null => {
    const trimmed = value.trim();
    if (!trimmed) return t("settings.modes.editor.error_name_required");
    if (trimmed.length > MAX_NAME_LENGTH) {
      return t("settings.modes.editor.error_name_too_long");
    }
    return null;
  };

  const validatePrompt = (value: string): string | null => {
    const trimmed = value.trim();
    if (!trimmed) return t("settings.modes.editor.error_prompt_required");
    if (trimmed.length > MAX_PROMPT_LENGTH) {
      return t("settings.modes.editor.error_prompt_too_long");
    }
    return null;
  };

  useEffect(() => {
    const handleDocumentKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        if (saving) return;
        event.preventDefault();
        event.stopPropagation();
        onClose();
        return;
      }

      if (event.key === "Tab" && dialogRef.current) {
        trapTabFocus(event, dialogRef.current);
      }
    };

    document.addEventListener("keydown", handleDocumentKeyDown);
    return () => document.removeEventListener("keydown", handleDocumentKeyDown);
  }, [saving, onClose]);

  const handleBackdropClick = (event: ReactMouseEvent<HTMLDivElement>) => {
    if (event.target === event.currentTarget && !saving) {
      onClose();
    }
  };

  const handleTestPrompt = async () => {
    const nextPromptError = validatePrompt(prompt);
    setPromptError(nextPromptError);
    setTestOutput(null);
    if (nextPromptError) return;

    const llmEngine = getStringSetting(settings.llm_engine, "").trim();
    if (!llmEngine || llmEngine === "off" || llmEngine === "rule_based") {
      setTestError(t("settings.modes.editor.error_llm_off"));
      return;
    }

    setTestError(null);
    setTesting(true);
    try {
      const targetLang =
        language || getStringSetting(settings.stt_language, "en");
      const output = await testCustomModePrompt(
        prompt.trim(),
        sampleText.trim(),
        targetLang,
      );
      setTestOutput(output);
    } catch (err: unknown) {
      setTestError(
        t("settings.modes.editor.error_test_failed", {
          reason: formatTauriError(err),
        }),
      );
    } finally {
      setTesting(false);
    }
  };

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const nextNameError = validateName(name);
    const nextPromptError = validatePrompt(prompt);
    setNameError(nextNameError);
    setPromptError(nextPromptError);
    setSaveError(null);

    if (nextNameError || nextPromptError) return;

    const payload: CustomModeInput = {
      name: name.trim(),
      icon,
      default_language: language || null,
      prompt: prompt.trim(),
    };

    setSaving(true);
    try {
      const saved = initial.id
        ? await updateMode(initial.id, payload)
        : await createMode(payload);
      onSaved(saved, isEdit);
    } catch (err: unknown) {
      setSaveError(
        t("settings.modes.editor.error_save_failed", {
          reason: formatTauriError(err),
        }),
      );
    } finally {
      setSaving(false);
    }
  };

  const promptOverLimit = prompt.trim().length > MAX_PROMPT_LENGTH;

  return (
    <div
      className="fixed inset-0 z-[70] flex items-center justify-center bg-black/60 p-4"
      onClick={handleBackdropClick}
    >
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        tabIndex={-1}
        className="max-h-[calc(100vh-32px)] w-full max-w-lg overflow-y-auto rounded-[14px] border border-vx-border-default bg-vx-bg-surface p-5 shadow-vx-dock focus:outline-none"
      >
        <div className="mb-4 flex items-center justify-between gap-3">
          <h2
            id={titleId}
            className="text-base font-semibold text-vx-text-primary"
          >
            {isEdit
              ? t("settings.modes.editor.edit_title")
              : t("settings.modes.editor.create_title")}
          </h2>
          <IconButton
            icon={<X className="h-4 w-4" strokeWidth={1.75} />}
            label={t("settings.modes.editor.close")}
            disabled={saving}
            onClick={onClose}
          />
        </div>

        <form onSubmit={(e) => void handleSubmit(e)} className="space-y-4">
          <div className="space-y-1">
            <Input
              ref={nameInputRef}
              label={t("settings.modes.editor.name_label")}
              placeholder={t("settings.modes.editor.name_placeholder")}
              value={name}
              onChange={(e) => {
                setName(e.target.value);
                if (nameError) setNameError(validateName(e.target.value));
              }}
              onBlur={() => setNameError(validateName(name))}
              aria-invalid={Boolean(nameError)}
              aria-describedby={nameError ? nameErrorId : undefined}
              disabled={saving}
              className={nameError ? "border-vx-semantic-error" : ""}
            />
            {nameError && (
              <p
                id={nameErrorId}
                role="alert"
                className="text-xs text-vx-semantic-error"
              >
                {nameError}
              </p>
            )}
          </div>

          <div className="space-y-1.5">
            <span
              id={iconLabelId}
              className="block text-xs font-medium text-vx-text-secondary"
            >
              {t("settings.modes.editor.icon_label")}
            </span>
            <div
              role="group"
              aria-labelledby={iconLabelId}
              className="grid grid-cols-4 gap-1.5 sm:grid-cols-8"
            >
              {CUSTOM_MODE_ICONS.map((iconId) => {
                const selected = icon === iconId;
                const iconLabel = ICON_LABELS[iconId];
                return (
                  <button
                    key={iconId}
                    type="button"
                    aria-pressed={selected}
                    aria-label={iconLabel}
                    title={iconLabel}
                    disabled={saving}
                    onClick={() => setIcon(iconId)}
                    className={`flex h-10 items-center justify-center rounded-[8px] border transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-vx-accent-ember sm:h-9 ${
                      selected
                        ? "border-vx-accent-ember bg-vx-accent-ember-soft text-vx-accent-ember"
                        : "border-vx-border-default bg-vx-bg-subtle text-vx-text-secondary hover:border-vx-border-strong hover:text-vx-text-primary"
                    }`}
                  >
                    <CustomModeIcon icon={iconId} className="h-4 w-4" />
                  </button>
                );
              })}
            </div>
          </div>

          <Select
            label={t("settings.modes.editor.language_label")}
            options={languageOptions}
            value={language}
            disabled={saving}
            onChange={(e) => setLanguage(e.target.value)}
          />

          <div className="space-y-1.5">
            <div className="flex items-center justify-between gap-2">
              <label
                htmlFor={promptId}
                className="text-xs font-medium text-vx-text-secondary"
              >
                {t("settings.modes.editor.prompt_label")}
              </label>
              <span
                className={`font-mono text-[11px] tabular-nums ${
                  promptOverLimit
                    ? "text-vx-semantic-error"
                    : "text-vx-text-muted"
                }`}
              >
                {prompt.trim().length} / {MAX_PROMPT_LENGTH}
              </span>
            </div>
            <textarea
              id={promptId}
              value={prompt}
              placeholder={t("settings.modes.editor.prompt_placeholder")}
              disabled={saving}
              onChange={(e) => {
                setPrompt(e.target.value);
                if (promptError) setPromptError(validatePrompt(e.target.value));
              }}
              onBlur={() => setPromptError(validatePrompt(prompt))}
              aria-invalid={Boolean(promptError)}
              aria-describedby={promptError ? promptErrorId : undefined}
              className={`min-h-[110px] w-full resize-y rounded-[8px] border bg-vx-bg-subtle px-3 py-2 text-[13px] leading-5 text-vx-text-primary placeholder:text-vx-text-muted focus:border-vx-accent-ember focus:outline-none focus:ring-1 focus:ring-vx-accent-ember ${
                promptError
                  ? "border-vx-semantic-error"
                  : "border-vx-border-default"
              }`}
            />
            {promptError && (
              <p
                id={promptErrorId}
                role="alert"
                className="text-xs text-vx-semantic-error"
              >
                {promptError}
              </p>
            )}
            <p className="text-xs text-vx-text-secondary">
              {t("settings.modes.editor.prompt_hint")}
            </p>
          </div>

          <section className="space-y-2.5 rounded-[10px] border border-vx-border-subtle bg-vx-bg-subtle/70 p-3.5">
            <h3 className="text-[11px] font-medium uppercase tracking-[0.1em] text-vx-text-secondary">
              {t("settings.modes.editor.sandbox_title")}
            </h3>
            <div className="space-y-1.5">
              <label
                htmlFor={sampleId}
                className="block text-xs font-medium text-vx-text-secondary"
              >
                {t("settings.modes.editor.sample_label")}
              </label>
              <textarea
                id={sampleId}
                value={sampleText}
                placeholder={t("settings.modes.editor.sample_placeholder")}
                disabled={testing || saving}
                onChange={(e) => setSampleText(e.target.value)}
                className="min-h-[68px] w-full resize-y rounded-[8px] border border-vx-border-default bg-vx-bg-surface px-3 py-2 text-[13px] leading-5 text-vx-text-primary placeholder:text-vx-text-muted focus:border-vx-accent-ember focus:outline-none focus:ring-1 focus:ring-vx-accent-ember"
              />
            </div>

            <div className="flex justify-end">
              <Button
                type="button"
                variant="secondary"
                size="sm"
                disabled={testing || saving}
                onClick={() => void handleTestPrompt()}
              >
                {testing ? (
                  <Loader2
                    className="h-3.5 w-3.5 animate-spin motion-reduce:animate-none"
                    strokeWidth={1.75}
                    aria-hidden="true"
                  />
                ) : (
                  <Sparkles
                    className="h-3.5 w-3.5"
                    strokeWidth={1.75}
                    aria-hidden="true"
                  />
                )}
                {testing
                  ? t("settings.modes.editor.testing_btn")
                  : t("settings.modes.editor.test_btn")}
              </Button>
            </div>

            {testError && (
              <div
                role="alert"
                className="rounded-[8px] border border-vx-semantic-error/30 bg-vx-semantic-error-soft px-3 py-2 text-xs text-vx-semantic-error"
              >
                {testError}
              </div>
            )}

            {testOutput !== null && (
              <div
                role="status"
                aria-live="polite"
                className="space-y-1 rounded-[8px] border border-vx-border-default bg-vx-bg-surface px-3 py-2.5"
              >
                <span className="block text-[11px] font-medium uppercase tracking-[0.08em] text-vx-text-secondary">
                  {t("settings.modes.editor.preview_label")}
                </span>
                <p className="whitespace-pre-wrap text-[13px] leading-5 text-vx-text-primary">
                  {testOutput}
                </p>
              </div>
            )}
          </section>

          {saveError && (
            <div
              role="alert"
              className="rounded-[8px] border border-vx-semantic-error/30 bg-vx-semantic-error-soft px-3 py-2 text-xs text-vx-semantic-error"
            >
              {saveError}
            </div>
          )}

          <div className="flex flex-wrap items-center justify-end gap-2 pt-1">
            <Button
              type="button"
              variant="ghost"
              disabled={saving}
              onClick={onClose}
            >
              {t("common.cancel")}
            </Button>
            <Button type="submit" variant="primary" disabled={saving}>
              {saving
                ? t("settings.modes.editor.saving_btn")
                : t("settings.modes.editor.save_btn")}
            </Button>
          </div>
        </form>
      </div>
    </div>
  );
}
