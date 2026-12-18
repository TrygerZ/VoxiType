import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Check,
  ChevronDown,
  ExternalLink,
  Loader2,
  RefreshCw,
  XCircle,
} from "lucide-react";

import { useDebouncedApiKey } from "../../hooks/useDebouncedApiKey";
import { invokeAction } from "../../lib/invokeAction";
import { type Translate, useT } from "../../lib/i18n";
import {
  type ApiBaseUrlValidation,
  type EncryptedApiKeyKey,
  LLM_PROVIDER_PRESETS,
  type LlmProviderPresetInfo,
  getLlmPreset,
  validateApiBaseUrl,
} from "../../lib/providers";
import { getBooleanSetting, getStringSetting } from "../../lib/settingsGuards";
import {
  errorCode,
  fetchLlmModels,
  formatTauriError,
  openUrl,
  testLlmProvider,
} from "../../lib/tauri";
import { useSettingsStore } from "../../stores/settingsStore";
import type { Settings } from "../../types/app";
import { Button } from "../ui/Button";
import { Input } from "../ui/Input";
import { Select } from "../ui/Select";
import { StatusBadge } from "../ui/StatusBadge";
import { Switch } from "../ui/Switch";
import { toast } from "../ui/Toast";
import { SettingsGroup, SettingsHeader, SettingsRow } from "./SettingsLayout";

type UnifiedLlmEngine =
  | "off"
  | "rule_based"
  | "openai_compatible"
  | "anthropic";

type TestStatus = "idle" | "testing" | "ok" | "fail" | "err";

interface TestState {
  status: TestStatus;
  error?: string;
}

const SAVE_DEBOUNCE_MS = 600;
const TEST_STATUS_RESET_MS = 4000;

const CLOUD_PRESETS = LLM_PROVIDER_PRESETS.filter(
  (preset) => preset.engine === "openai_compatible" && !preset.isLocal,
);
const LOCAL_PRESETS = LLM_PROVIDER_PRESETS.filter(
  (preset) => preset.engine === "openai_compatible" && preset.isLocal,
);
const DEFAULT_COMPAT_PRESET =
  getLlmPreset("groq") ?? CLOUD_PRESETS[0] ?? LLM_PROVIDER_PRESETS[0];
const ANTHROPIC_PRESET =
  getLlmPreset("anthropic") ??
  LLM_PROVIDER_PRESETS[LLM_PROVIDER_PRESETS.length - 1];

function resolveEngine(raw: string): UnifiedLlmEngine {
  switch (raw) {
    case "off":
    case "rule_based":
    case "openai_compatible":
    case "anthropic":
      return raw;
    default:
      return "off";
  }
}

function resolveCompatPreset(rawProvider: string): LlmProviderPresetInfo {
  const found = getLlmPreset(rawProvider);
  if (found && found.engine === "openai_compatible") return found;
  return DEFAULT_COMPAT_PRESET;
}

function urlValidationMessage(
  code: ApiBaseUrlValidation,
  t: Translate,
): string | null {
  switch (code) {
    case "ok":
      return null;
    case "empty":
      return t("validation.url_empty");
    case "invalid_url":
      return t("validation.url_invalid");
    case "https_required":
      return t("validation.url_https_required");
    case "loopback_required":
      return t("validation.url_loopback_required");
    case "forbidden_host":
      return t("validation.url_forbidden_host");
  }
}

function isSttKeySaved(
  settings: Settings,
  target: "groq" | "openai",
): boolean {
  if (target === "groq") {
    return getBooleanSetting(settings.groq_api_key_set, false);
  }
  return getBooleanSetting(settings.openai_api_key_set, false);
}

function isApiKeySaved(
  settings: Settings,
  key: EncryptedApiKeyKey,
): boolean {
  return getBooleanSetting(settings[`${key}_set`], false);
}

function useDebouncedField(
  storedValue: string,
  syncKey: string,
  settingKey: string,
  update: (key: string, value: unknown) => Promise<void>,
  isValid: (value: string) => boolean,
  skipNextSyncRef?: { current: boolean },
) {
  const [localValue, setLocalValue] = useState(storedValue);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const pendingRef = useRef<string | null>(null);
  const updateRef = useRef(update);
  updateRef.current = update;
  const isValidRef = useRef(isValid);
  isValidRef.current = isValid;

  useEffect(() => {
    if (skipNextSyncRef?.current) {
      skipNextSyncRef.current = false;
      return;
    }
    setLocalValue(storedValue);
  }, [storedValue, syncKey, skipNextSyncRef]);

  const cancel = useCallback(() => {
    if (timerRef.current) {
      clearTimeout(timerRef.current);
      timerRef.current = null;
    }
    pendingRef.current = null;
  }, []);

  const flush = useCallback(() => {
    if (timerRef.current) {
      clearTimeout(timerRef.current);
      timerRef.current = null;
    }
    const pending = pendingRef.current;
    pendingRef.current = null;
    if (pending === null) return;
    const trimmed = pending.trim();
    if (isValidRef.current(trimmed)) {
      void invokeAction(() => updateRef.current(settingKey, trimmed));
    }
  }, [settingKey]);

  useEffect(() => flush, [flush]);

  const onChange = useCallback(
    (value: string) => {
      setLocalValue(value);
      if (timerRef.current) {
        clearTimeout(timerRef.current);
        timerRef.current = null;
      }
      const trimmed = value.trim();
      if (!isValidRef.current(trimmed)) {
        pendingRef.current = null;
        return;
      }
      pendingRef.current = value;
      timerRef.current = setTimeout(() => {
        timerRef.current = null;
        pendingRef.current = null;
        void invokeAction(() => updateRef.current(settingKey, trimmed));
      }, SAVE_DEBOUNCE_MS);
    },
    [settingKey],
  );

  return { localValue, setLocalValue, onChange, flush, cancel };
}

export function LLMTab() {
  const t = useT();
  const settings = useSettingsStore((s) => s.settings);
  const update = useSettingsStore((s) => s.update);

  const engine = resolveEngine(getStringSetting(settings.llm_engine, "off"));
  const compatPreset = resolveCompatPreset(
    getStringSetting(settings.llm_provider, DEFAULT_COMPAT_PRESET.id),
  );
  const activePreset =
    engine === "anthropic" ? ANTHROPIC_PRESET : compatPreset;

  const reuseSttKey =
    activePreset.canReuseSttKey !== undefined
      ? getBooleanSetting(settings.llm_reuse_stt_key, true)
      : false;
  const sttKeySet =
    activePreset.canReuseSttKey !== undefined
      ? isSttKeySaved(settings, activePreset.canReuseSttKey)
      : false;

  const storedBaseUrl = activePreset.editableBaseUrl
    ? getStringSetting(settings.llm_base_url, activePreset.baseUrl)
    : activePreset.baseUrl;
  const storedModel = getStringSetting(
    settings.llm_model,
    activePreset.defaultModel,
  );

  const [baseUrlTouched, setBaseUrlTouched] = useState(false);
  const [modelTouched, setModelTouched] = useState(false);
  const [fetchedModels, setFetchedModels] = useState<string[]>([]);
  const [fetchingModels, setFetchingModels] = useState(false);
  const [fetchEmpty, setFetchEmpty] = useState(false);
  const [fetchError, setFetchError] = useState<string | null>(null);
  const [testState, setTestState] = useState<TestState>({ status: "idle" });
  const testTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    return () => {
      if (testTimerRef.current) clearTimeout(testTimerRef.current);
    };
  }, []);

  const syncKey = `${engine}:${activePreset.id}`;

  const {
    localValue: localBaseUrl,
    setLocalValue: setLocalBaseUrl,
    onChange: onBaseUrlChange,
    flush: flushBaseUrlSave,
    cancel: cancelBaseUrlSave,
  } = useDebouncedField(
    storedBaseUrl,
    syncKey,
    "llm_base_url",
    update,
    (value) => validateApiBaseUrl(value, activePreset.isLocal) === "ok",
  );

  const skipNextModelSyncRef = useRef(false);

  const {
    localValue: localModel,
    setLocalValue: setLocalModel,
    onChange: onModelChange,
    flush: flushModelSave,
    cancel: cancelModelSave,
  } = useDebouncedField(
    storedModel,
    syncKey,
    "llm_model",
    update,
    (value) => value.trim().length > 0,
    skipNextModelSyncRef,
  );

  const savedKeySet = isApiKeySaved(settings, activePreset.apiKeySetting);
  const { localKey, onKeyChange } = useDebouncedApiKey(
    getStringSetting(settings[activePreset.apiKeySetting], ""),
    update,
    t("settings.llm.saved"),
    activePreset.apiKeySetting,
  );

  const resetTransientState = () => {
    setTestState({ status: "idle" });
    setFetchedModels([]);
    setFetchEmpty(false);
    setFetchError(null);
    setBaseUrlTouched(false);
    setModelTouched(false);
  };

  const handleEngineChange = (rawEngine: string) => {
    const nextEngine = resolveEngine(rawEngine);
    cancelModelSave();
    cancelBaseUrlSave();
    resetTransientState();

    void invokeAction(async () => {
      await update("llm_engine", nextEngine);
      if (nextEngine === "anthropic") {
        await update("llm_provider", ANTHROPIC_PRESET.id);
        const current = getStringSetting(settings.llm_model, "").trim();
        if (!current || !current.startsWith("claude-")) {
          setLocalModel(ANTHROPIC_PRESET.defaultModel);
          await update("llm_model", ANTHROPIC_PRESET.defaultModel);
        }
      } else if (nextEngine === "openai_compatible") {
        const nextPreset = resolveCompatPreset(
          getStringSetting(settings.llm_provider, ""),
        );
        const existingUrl = getStringSetting(settings.llm_base_url, "").trim();
        const nextUrl =
          nextPreset.editableBaseUrl && existingUrl
            ? existingUrl
            : nextPreset.baseUrl;
        setLocalBaseUrl(nextUrl);
        await update("llm_provider", nextPreset.id);
        await update("llm_base_url", nextUrl);
        const currentModel = getStringSetting(settings.llm_model, "").trim();
        const shouldResetModel =
          Boolean(nextPreset.defaultModel) &&
          (!currentModel ||
            currentModel.startsWith("claude-") ||
            getStringSetting(settings.llm_provider, "") !== nextPreset.id);
        if (shouldResetModel) {
          setLocalModel(nextPreset.defaultModel);
          await update("llm_model", nextPreset.defaultModel);
        }
      }
    });
  };

  const handlePresetChange = (nextPresetId: string) => {
    const nextPreset = resolveCompatPreset(nextPresetId);
    cancelModelSave();
    cancelBaseUrlSave();
    resetTransientState();
    setLocalBaseUrl(nextPreset.baseUrl);
    if (!nextPreset.defaultModel) {
      // Prevent the upcoming syncKey effect from restoring the previous preset's
      // stored llm_model while the user picks or fetches a model for this preset.
      skipNextModelSyncRef.current = true;
    }
    setLocalModel(nextPreset.defaultModel);

    void invokeAction(async () => {
      await update("llm_provider", nextPreset.id);
      await update("llm_base_url", nextPreset.baseUrl);
      if (nextPreset.defaultModel) {
        await update("llm_model", nextPreset.defaultModel);
      }
    });
  };

  const handleModelSelect = (selected: string) => {
    if (!selected) return;
    cancelModelSave();
    setModelTouched(false);
    setTestState({ status: "idle" });
    setLocalModel(selected);
    void invokeAction(() => update("llm_model", selected));
  };

  const effectiveBaseUrl = activePreset.editableBaseUrl
    ? localBaseUrl.trim()
    : activePreset.baseUrl;

  const urlValidation: ApiBaseUrlValidation =
    engine === "openai_compatible"
      ? validateApiBaseUrl(effectiveBaseUrl, activePreset.isLocal)
      : "ok";

  const showUrlError =
    engine === "openai_compatible" &&
    urlValidation !== "ok" &&
    (localBaseUrl.trim().length > 0 || baseUrlTouched);
  const urlErrorText = showUrlError
    ? urlValidationMessage(urlValidation, t)
    : null;

  const modelEmpty = localModel.trim().length === 0;
  const showModelError = modelEmpty && modelTouched;

  const hasCredentials = activePreset.isLocal
    ? true
    : activePreset.canReuseSttKey !== undefined && reuseSttKey
      ? sttKeySet
      : localKey.trim().length > 0 || savedKeySet;

  const effectiveApiKey =
    activePreset.canReuseSttKey !== undefined && reuseSttKey
      ? null
      : localKey.trim() || null;

  const canFetchModels =
    !fetchingModels && urlValidation === "ok" && hasCredentials;

  const canTestConnection =
    testState.status !== "testing" &&
    urlValidation === "ok" &&
    !modelEmpty &&
    hasCredentials;

  const handleFetchModels = async () => {
    if (engine !== "openai_compatible" && engine !== "anthropic") return;
    if (urlValidation !== "ok") {
      setBaseUrlTouched(true);
      return;
    }
    if (!hasCredentials) return;

    setFetchingModels(true);
    setFetchEmpty(false);
    setFetchError(null);
    try {
      const models = await fetchLlmModels({
        engine,
        provider: activePreset.id,
        apiKey: effectiveApiKey,
        baseUrl: engine === "openai_compatible" ? effectiveBaseUrl : null,
        reuseSttKey:
          activePreset.canReuseSttKey !== undefined ? reuseSttKey : false,
      });
      setFetchedModels(models);
      setFetchEmpty(models.length === 0);
    } catch (e: unknown) {
      const msg = t("settings.llm.fetch_models_failed", {
        reason: formatTauriError(e),
      });
      setFetchError(msg);
      toast(msg, "error");
    } finally {
      setFetchingModels(false);
    }
  };

  const handleTestConnection = async () => {
    if (engine !== "openai_compatible" && engine !== "anthropic") return;
    if (urlValidation !== "ok") {
      setBaseUrlTouched(true);
      return;
    }
    const trimmedModel = localModel.trim();
    if (!trimmedModel) {
      setModelTouched(true);
      return;
    }
    if (!hasCredentials) return;

    if (testTimerRef.current) {
      clearTimeout(testTimerRef.current);
      testTimerRef.current = null;
    }
    setTestState({ status: "testing" });
    try {
      await testLlmProvider({
        engine,
        provider: activePreset.id,
        apiKey: effectiveApiKey,
        baseUrl: engine === "openai_compatible" ? effectiveBaseUrl : null,
        model: trimmedModel,
        reuseSttKey:
          activePreset.canReuseSttKey !== undefined ? reuseSttKey : false,
      });
      setTestState({ status: "ok" });
      toast(t("settings.llm.connected"));
    } catch (e: unknown) {
      const code = errorCode(e);
      if (code === "LlmApiKeyInvalid" || code === "SttApiKeyInvalid") {
        setTestState({ status: "fail" });
        toast(t("settings.llm.invalid_key"), "error");
      } else {
        const msg = formatTauriError(e);
        setTestState({ status: "err", error: msg });
        toast(msg, "error");
      }
    } finally {
      testTimerRef.current = setTimeout(() => {
        setTestState({ status: "idle" });
        testTimerRef.current = null;
      }, TEST_STATUS_RESET_MS);
    }
  };

  const suggestedModels = useMemo(() => {
    const merged: string[] = [];
    const seen = new Set<string>();
    const source =
      fetchedModels.length > 0 ? fetchedModels : [...activePreset.models];
    for (const model of source) {
      if (!seen.has(model)) {
        seen.add(model);
        merged.push(model);
      }
    }
    return merged;
  }, [fetchedModels, activePreset.models]);

  return (
    <div>
      <SettingsHeader
        title={t("settings.llm.title")}
        description={t("settings.llm.desc")}
      />

      <SettingsGroup title={t("settings.llm.engine_group")}>
        <SettingsRow label={t("settings.llm.formatter")}>
          <Select
            aria-label={t("settings.llm.formatter")}
            options={[
              { value: "off", label: t("settings.llm.engine_off") },
              {
                value: "rule_based",
                label: t("settings.llm.engine_rule_based"),
              },
              {
                value: "openai_compatible",
                label: t("settings.llm.engine_openai_compatible"),
              },
              {
                value: "anthropic",
                label: t("settings.llm.engine_anthropic"),
              },
            ]}
            value={engine}
            onChange={(e) => handleEngineChange(e.target.value)}
            className="w-full sm:w-56"
          />
        </SettingsRow>
      </SettingsGroup>

      {(engine === "openai_compatible" || engine === "anthropic") && (
        <SettingsGroup
          title={
            engine === "anthropic"
              ? t("settings.llm.engine_anthropic")
              : t("settings.llm.engine_openai_compatible")
          }
        >
          <div className="flex flex-col gap-4 px-4 py-4">
            {engine === "openai_compatible" && (
              <>
                <PresetSelect
                  value={compatPreset.id}
                  onChange={handlePresetChange}
                  t={t}
                />

                <BaseUrlField
                  value={localBaseUrl}
                  readOnly={!activePreset.editableBaseUrl}
                  errorText={urlErrorText}
                  onChange={(value) => {
                    setTestState({ status: "idle" });
                    setBaseUrlTouched(true);
                    onBaseUrlChange(value);
                  }}
                  onBlur={() => {
                    setBaseUrlTouched(true);
                    flushBaseUrlSave();
                  }}
                  t={t}
                />

                {activePreset.canReuseSttKey !== undefined && (
                  <ReuseSttKeyRow
                    providerName={activePreset.name}
                    checked={reuseSttKey}
                    sttKeySet={sttKeySet}
                    onChange={(next) => {
                      setTestState({ status: "idle" });
                      void invokeAction(() =>
                        update("llm_reuse_stt_key", next),
                      );
                    }}
                    t={t}
                  />
                )}
              </>
            )}

            {!(activePreset.canReuseSttKey !== undefined && reuseSttKey) && (
              <ApiKeySection
                preset={activePreset}
                value={localKey}
                savedKeySet={savedKeySet}
                onChange={(value) => {
                  setTestState({ status: "idle" });
                  onKeyChange(value);
                }}
                t={t}
              />
            )}

            <ModelSection
              localModel={localModel}
              suggestedModels={suggestedModels}
              defaultPlaceholder={
                activePreset.defaultModel || t("settings.llm.model_placeholder")
              }
              fetching={fetchingModels}
              canFetch={canFetchModels}
              fetchEmpty={fetchEmpty}
              fetchError={fetchError}
              showEmptyError={showModelError}
              onFetch={() => void handleFetchModels()}
              onSelectModel={handleModelSelect}
              onModelChange={(value) => {
                setTestState({ status: "idle" });
                setModelTouched(true);
                onModelChange(value);
              }}
              onModelBlur={() => {
                setModelTouched(true);
                flushModelSave();
              }}
              t={t}
            />

            <TestConnectionFooter
              testState={testState}
              canTest={canTestConnection}
              onTest={() => void handleTestConnection()}
              t={t}
            />
          </div>
        </SettingsGroup>
      )}
    </div>
  );
}

function PresetSelect({
  value,
  onChange,
  t,
}: {
  value: string;
  onChange: (value: string) => void;
  t: Translate;
}) {
  const selectId = useId();
  return (
    <label htmlFor={selectId} className="flex flex-col gap-1.5">
      <span className="text-xs font-medium text-vx-text-secondary">
        {t("settings.llm.preset_label")}
      </span>
      <div className="relative">
        <select
          id={selectId}
          value={value}
          onChange={(e) => onChange(e.target.value)}
          className="w-full appearance-none rounded-[8px] bg-vx-bg-subtle border border-vx-border-default px-3 py-2 pr-9 text-[13px] leading-[18px] text-vx-text-primary transition-[border-color,box-shadow] duration-[120ms] ease-[var(--ease-vx-out)] focus:outline-none focus:border-vx-accent-ember focus:ring-1 focus:ring-vx-accent-ember"
        >
          <optgroup label={t("settings.llm.preset_group_cloud")}>
            {CLOUD_PRESETS.map((preset) => (
              <option
                key={preset.id}
                value={preset.id}
                className="bg-vx-bg-surface text-vx-text-primary"
              >
                {preset.name}
              </option>
            ))}
          </optgroup>
          <optgroup label={t("settings.llm.preset_group_local")}>
            {LOCAL_PRESETS.map((preset) => (
              <option
                key={preset.id}
                value={preset.id}
                className="bg-vx-bg-surface text-vx-text-primary"
              >
                {preset.name}
              </option>
            ))}
          </optgroup>
        </select>
        <ChevronDown className="pointer-events-none absolute right-3 top-1/2 h-4 w-4 -translate-y-1/2 text-vx-text-muted" />
      </div>
    </label>
  );
}

function BaseUrlField({
  value,
  readOnly,
  errorText,
  onChange,
  onBlur,
  t,
}: {
  value: string;
  readOnly: boolean;
  errorText: string | null;
  onChange: (value: string) => void;
  onBlur: () => void;
  t: Translate;
}) {
  return (
    <div className="flex flex-col gap-1.5">
      <Input
        label={t("settings.llm.base_url")}
        placeholder={t("settings.llm.base_url_placeholder")}
        value={value}
        readOnly={readOnly}
        aria-invalid={errorText ? true : undefined}
        onChange={(e) => onChange(e.target.value)}
        onBlur={onBlur}
        className={
          errorText
            ? "border-vx-semantic-error focus:border-vx-semantic-error focus:ring-vx-semantic-error"
            : readOnly
              ? "cursor-default text-vx-text-secondary"
              : ""
        }
      />
      {errorText && (
        <p role="alert" className="text-xs text-vx-semantic-error">
          {errorText}
        </p>
      )}
    </div>
  );
}

function ReuseSttKeyRow({
  providerName,
  checked,
  sttKeySet,
  onChange,
  t,
}: {
  providerName: string;
  checked: boolean;
  sttKeySet: boolean;
  onChange: (checked: boolean) => void;
  t: Translate;
}) {
  const label = t("settings.llm.reuse_stt_key", { provider: providerName });
  return (
    <div className="flex flex-wrap items-center justify-between gap-2.5 rounded-[8px] border border-vx-border-subtle bg-vx-bg-subtle px-3 py-2.5">
      <div className="flex min-w-0 flex-wrap items-center gap-2">
        <span className="text-xs font-medium text-vx-text-primary">
          {label}
        </span>
        {sttKeySet ? (
          <StatusBadge tone="success">
            <Check className="h-3 w-3" />
            {t("settings.llm.reuse_stt_key_set", { provider: providerName })}
          </StatusBadge>
        ) : (
          <StatusBadge tone="warning">
            <AlertTriangle className="h-3 w-3" />
            {t("settings.llm.reuse_stt_key_missing", {
              provider: providerName,
            })}
          </StatusBadge>
        )}
      </div>
      <Switch checked={checked} onChange={onChange} ariaLabel={label} />
    </div>
  );
}

function ApiKeySection({
  preset,
  value,
  savedKeySet,
  onChange,
  t,
}: {
  preset: LlmProviderPresetInfo;
  value: string;
  savedKeySet: boolean;
  onChange: (value: string) => void;
  t: Translate;
}) {
  const inputId = useId();
  const labelText = preset.isLocal
    ? t("settings.llm.api_key_optional_local")
    : t("settings.llm.provider_api_key", { provider: preset.name });

  return (
    <div className="flex flex-col gap-1.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <label
          htmlFor={inputId}
          className="text-xs font-medium text-vx-text-secondary"
        >
          {labelText}
        </label>
        {preset.consoleUrl && (
          <button
            type="button"
            onClick={() =>
              void invokeAction(() => openUrl(preset.consoleUrl ?? ""))
            }
            className="inline-flex items-center gap-1 rounded-[4px] text-xs font-medium text-vx-text-secondary transition-colors hover:text-vx-text-primary focus:outline-none focus-visible:ring-2 focus-visible:ring-vx-accent-ember"
          >
            {t("settings.llm.open_console")}
            <ExternalLink className="h-3 w-3" />
          </button>
        )}
      </div>
      <Input
        id={inputId}
        type="password"
        showPasswordToggle
        placeholder={
          savedKeySet
            ? t("settings.llm.saved_placeholder")
            : (preset.keyPlaceholder ?? "")
        }
        value={value}
        onChange={(e) => onChange(e.target.value)}
      />
    </div>
  );
}

function ModelSection({
  localModel,
  suggestedModels,
  defaultPlaceholder,
  fetching,
  canFetch,
  fetchEmpty,
  fetchError,
  showEmptyError,
  onFetch,
  onSelectModel,
  onModelChange,
  onModelBlur,
  t,
}: {
  localModel: string;
  suggestedModels: string[];
  defaultPlaceholder: string;
  fetching: boolean;
  canFetch: boolean;
  fetchEmpty: boolean;
  fetchError: string | null;
  showEmptyError: boolean;
  onFetch: () => void;
  onSelectModel: (model: string) => void;
  onModelChange: (value: string) => void;
  onModelBlur: () => void;
  t: Translate;
}) {
  const inputId = useId();
  const inSuggested = suggestedModels.includes(localModel.trim());

  const selectOptions = useMemo(() => {
    const opts = suggestedModels.map((model) => ({
      value: model,
      label: model,
    }));
    if (!inSuggested && suggestedModels.length > 0) {
      opts.unshift({
        value: "",
        label: t("settings.llm.model_placeholder"),
      });
    }
    return opts;
  }, [suggestedModels, inSuggested, t]);

  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <label
          htmlFor={inputId}
          className="text-xs font-medium text-vx-text-secondary"
        >
          {t("settings.llm.model_label")}
        </label>
        <Button
          variant="secondary"
          size="sm"
          onClick={onFetch}
          disabled={!canFetch}
        >
          <RefreshCw
            className={`h-3.5 w-3.5 ${fetching ? "animate-spin motion-reduce:animate-none" : ""}`}
          />
          {fetching
            ? t("settings.llm.fetching_models")
            : t("settings.llm.fetch_models")}
        </Button>
      </div>

      {suggestedModels.length > 0 && (
        <Select
          aria-label={`${t("settings.llm.model_label")} — ${t("settings.llm.preset_label")}`}
          options={selectOptions}
          value={inSuggested ? localModel.trim() : ""}
          onChange={(e) => onSelectModel(e.target.value)}
        />
      )}

      <Input
        id={inputId}
        placeholder={defaultPlaceholder}
        value={localModel}
        aria-invalid={showEmptyError ? true : undefined}
        onChange={(e) => onModelChange(e.target.value)}
        onBlur={onModelBlur}
        className={
          showEmptyError
            ? "border-vx-semantic-error focus:border-vx-semantic-error focus:ring-vx-semantic-error"
            : ""
        }
      />

      {showEmptyError && (
        <p role="alert" className="text-xs text-vx-semantic-error">
          {t("settings.llm.model_empty_error")}
        </p>
      )}
      {fetchEmpty && (
        <p className="text-xs text-vx-text-secondary">
          {t("settings.llm.fetch_models_empty")}
        </p>
      )}
      {fetchError && (
        <p role="alert" className="text-xs text-vx-semantic-error">
          {fetchError}
        </p>
      )}
    </div>
  );
}

function TestConnectionFooter({
  testState,
  canTest,
  onTest,
  t,
}: {
  testState: TestState;
  canTest: boolean;
  onTest: () => void;
  t: Translate;
}) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
      <div role="status" aria-live="polite" className="min-w-0">
        {testState.status === "testing" && (
          <StatusBadge tone="ember">
            <Loader2 className="h-3 w-3 animate-spin motion-reduce:animate-none" />
            {t("settings.llm.testing")}
          </StatusBadge>
        )}
        {testState.status === "ok" && (
          <StatusBadge tone="success">
            <Check className="h-3 w-3" />
            {t("settings.llm.connected")}
          </StatusBadge>
        )}
        {testState.status === "fail" && (
          <StatusBadge tone="error">
            <XCircle className="h-3 w-3" />
            {t("settings.llm.invalid_key")}
          </StatusBadge>
        )}
        {testState.status === "err" && (
          <StatusBadge tone="warning">
            <AlertTriangle className="h-3 w-3 shrink-0" />
            <span className="truncate max-w-[260px]">
              {testState.error || t("settings.llm.conn_fail")}
            </span>
          </StatusBadge>
        )}
      </div>
      <Button
        variant="secondary"
        size="sm"
        onClick={onTest}
        disabled={!canTest}
      >
        {t("settings.llm.test_conn")}
      </Button>
    </div>
  );
}
