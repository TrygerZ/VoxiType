import {
  type ButtonHTMLAttributes,
  type ReactNode,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  ArrowLeft,
  Check,
  ChevronRight,
  Cloud,
  Cpu,
  Download,
  ExternalLink,
  FolderOpen,
  HardDrive,
  Loader2,
  Sparkles,
  Terminal,
  XCircle,
} from "lucide-react";

import {
  type ApiBaseUrlValidation,
  STT_PROVIDERS,
  type SttProviderInfo,
  getSttProvider,
  validateApiBaseUrl,
} from "../../../lib/providers";
import { clampWhisperThreads } from "../../../lib/settingsGuards";
import {
  errorCode,
  formatTauriError,
  openUrl,
  pickSetupFile,
  testSttProvider,
  testWhisperCpp,
} from "../../../lib/tauri";
import type { SttEngineId } from "../../../types/app";
import { OfflineModelManager } from "../../settings/OfflineModelManager";
import { Button } from "../../ui/Button";
import { Input } from "../../ui/Input";
import { LanguageSelect } from "../../ui/LanguageSelect";
import { Select } from "../../ui/Select";
import { StatusBadge } from "../../ui/StatusBadge";
import { StepShell } from "../shared/StepShell";
import type { AiFormatChoice, Step, SttEngine, TestStatus, TFunc } from "../types";

const WHISPER_RELEASES_URL = "https://github.com/ggml-org/whisper.cpp/releases";
const WHISPER_SOURCE_URL = "https://github.com/ggml-org/whisper.cpp";
const WHISPER_MODELS_URL =
  "https://huggingface.co/ggerganov/whisper.cpp/tree/main";
const CUSTOM_MODEL_OPTION = "__custom__";
const CLOUD_PROVIDERS = STT_PROVIDERS.filter((provider) => !provider.isOffline);
const DEFAULT_CLOUD_PROVIDER = CLOUD_PROVIDERS[0];

function resolveActiveCloudProvider(engine: string): SttProviderInfo {
  const matched = getSttProvider(engine);
  if (matched && !matched.isOffline) return matched;
  return DEFAULT_CLOUD_PROVIDER;
}

function getBaseUrlErrorMessage(
  t: TFunc,
  validation: ApiBaseUrlValidation,
): string | null {
  switch (validation) {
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

interface SttSetupStepProps {
  step: Step;
  currentStepIdx: number;
  t: TFunc;
  error: string;
  busy: boolean;
  sttEngine: SttEngine;
  sttLanguage: string;
  sttModel: string;
  customBaseUrl: string;
  apiKey: string;
  apiKeySet?: boolean;
  aiFormat: AiFormatChoice;
  whisperBinary: string;
  whisperModel: string;
  whisperThreads: number;
  platform?: string;
  onEngineChange: (engine: SttEngine) => void;
  onLanguageChange: (language: string) => void;
  onModelIdChange: (model: string) => void;
  onCustomBaseUrlChange: (url: string) => void;
  onApiKeyChange: (value: string) => void;
  onAiFormatChange: (choice: AiFormatChoice) => void;
  onSave: () => void;
  onThreadsChange: (value: number) => void;
  onBinaryChange: (value: string) => void;
  onModelChange: (value: string) => void;
  onBack: () => void;
  onSkip: () => void;
}

export function SttSetupStep(props: SttSetupStepProps) {
  const {
    t,
    sttEngine,
    sttLanguage,
    sttModel,
    customBaseUrl,
    apiKey,
    apiKeySet = false,
    aiFormat,
    whisperBinary,
    whisperModel,
    whisperThreads,
  } = props;

  const isOffline = sttEngine === "whisper_cpp";
  const activeCloudProvider = resolveActiveCloudProvider(sttEngine);
  const lastCloudProviderRef = useRef<SttEngineId>(activeCloudProvider.id);
  if (!isOffline) {
    lastCloudProviderRef.current = activeCloudProvider.id;
  }

  const [cloudStatus, setCloudStatus] = useState<TestStatus>("idle");
  const [whisperStatus, setWhisperStatus] = useState<TestStatus>("idle");
  const [managedOfflineReady, setManagedOfflineReady] = useState(false);
  const [error, setError] = useState("");
  const [baseUrlTouched, setBaseUrlTouched] = useState(false);
  const cloudTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const whisperTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const presetIds = useMemo(
    () => new Set(activeCloudProvider.models.map((m) => m.id)),
    [activeCloudProvider],
  );
  const [customModelSelected, setCustomModelSelected] = useState(
    () =>
      Boolean(activeCloudProvider.supportsCustomModel) &&
      activeCloudProvider.models.length > 0 &&
      Boolean(sttModel) &&
      !presetIds.has(sttModel),
  );

  const prevProviderIdRef = useRef(activeCloudProvider.id);
  useEffect(() => {
    if (prevProviderIdRef.current !== activeCloudProvider.id) {
      prevProviderIdRef.current = activeCloudProvider.id;
      setCustomModelSelected(
        Boolean(activeCloudProvider.supportsCustomModel) &&
          activeCloudProvider.models.length > 0 &&
          Boolean(sttModel) &&
          !presetIds.has(sttModel),
      );
    }
  }, [activeCloudProvider, presetIds, sttModel]);

  useEffect(() => {
    return () => {
      if (cloudTimerRef.current) clearTimeout(cloudTimerRef.current);
      if (whisperTimerRef.current) clearTimeout(whisperTimerRef.current);
    };
  }, []);

  const baseUrlValidation = validateApiBaseUrl(customBaseUrl, false);
  const showBaseUrlError =
    !isOffline &&
    Boolean(activeCloudProvider.requiresBaseUrl) &&
    (baseUrlTouched || customBaseUrl.trim().length > 0) &&
    baseUrlValidation !== "ok";
  const baseUrlError = showBaseUrlError
    ? getBaseUrlErrorMessage(t, baseUrlValidation)
    : null;

  const effectiveModel =
    sttModel.trim() || activeCloudProvider.defaultModel || "";

  const canFollowCloud =
    !isOffline &&
    (activeCloudProvider.id === "groq" || activeCloudProvider.id === "openai");

  const handleModeSwitch = (mode: "cloud" | "offline") => {
    setError("");
    setBaseUrlTouched(false);
    if (mode === "offline") {
      if (!isOffline) props.onEngineChange("whisper_cpp");
      return;
    }
    if (isOffline) {
      props.onEngineChange(lastCloudProviderRef.current);
    }
  };

  const handleSelectCloudProvider = (provider: SttProviderInfo) => {
    setError("");
    setCloudStatus("idle");
    setBaseUrlTouched(false);
    props.onEngineChange(provider.id);
  };

  const testCloud = async () => {
    if (activeCloudProvider.requiresBaseUrl && baseUrlValidation !== "ok") {
      setBaseUrlTouched(true);
      return;
    }
    const trimmedKey = apiKey.trim();
    if (
      activeCloudProvider.id !== "custom_openai" &&
      !trimmedKey &&
      !apiKeySet
    ) {
      return;
    }
    await runStatus(setCloudStatus, cloudTimerRef, async () =>
      testSttProvider({
        provider: activeCloudProvider.id,
        apiKey: trimmedKey || null,
        baseUrl: activeCloudProvider.requiresBaseUrl
          ? customBaseUrl.trim() || null
          : null,
        model: effectiveModel || null,
      }),
    );
  };

  const testWhisper = async () => {
    const missing = validateWhisperSetup(whisperBinary, whisperModel, t);
    if (missing) {
      if (whisperTimerRef.current) {
        clearTimeout(whisperTimerRef.current);
        whisperTimerRef.current = null;
      }
      setError(missing);
      setWhisperStatus("fail");
      return;
    }
    await runStatus(setWhisperStatus, whisperTimerRef, async () =>
      testWhisperCpp(
        whisperBinary.trim(),
        whisperModel.trim(),
        sttLanguage,
        whisperThreads,
      ),
    );
  };

  const pick = async (
    kind: "whisper_binary" | "whisper_model",
    setValue: (value: string) => void,
  ) => {
    try {
      setError("");
      const file = await pickSetupFile(kind);
      if (file) setValue(file);
    } catch (e: unknown) {
      setError(formatTauriError(e));
    }
  };

  const save = () => {
    if (isOffline) {
      if (managedOfflineReady) {
        props.onSave();
        return;
      }
      const missing = validateWhisperSetup(whisperBinary, whisperModel, t);
      if (missing) {
        setError(missing);
        return;
      }
      props.onSave();
      return;
    }

    if (activeCloudProvider.requiresBaseUrl && baseUrlValidation !== "ok") {
      setBaseUrlTouched(true);
      return;
    }

    if (activeCloudProvider.id === "groq" && !apiKey.trim() && !apiKeySet) {
      setError(t("onboarding.stt.groq.key_required"));
      return;
    }

    if (
      activeCloudProvider.id !== "custom_openai" &&
      !apiKey.trim() &&
      !apiKeySet
    ) {
      setError(
        t("file.needs_provider_key", { provider: activeCloudProvider.name }),
      );
      return;
    }

    props.onSave();
  };

  const modelOptions = useMemo(() => {
    const list = activeCloudProvider.models.map((m) => ({
      value: m.id,
      label: m.label,
    }));
    if (activeCloudProvider.supportsCustomModel && list.length > 0) {
      list.push({
        value: CUSTOM_MODEL_OPTION,
        label: t("settings.stt.model_custom_option"),
      });
    }
    return list;
  }, [activeCloudProvider, t]);

  const selectedModelValue = customModelSelected
    ? CUSTOM_MODEL_OPTION
    : presetIds.has(sttModel)
      ? sttModel
      : activeCloudProvider.defaultModel;

  const canTestCloud =
    cloudStatus !== "testing" &&
    (!activeCloudProvider.requiresBaseUrl || baseUrlValidation === "ok") &&
    (activeCloudProvider.id === "custom_openai" ||
      Boolean(apiKey.trim() || apiKeySet));

  return (
    <StepShell
      step={props.step}
      currentStepIdx={props.currentStepIdx}
      t={t}
      title={t("onboarding.stt.title")}
      description={t("onboarding.stt.body")}
      error={error || props.error}
      wide
      actions={
        <>
          <Button variant="ghost" size="lg" onClick={props.onBack}>
            <ArrowLeft className="h-4 w-4" />
            {t("onboarding.back")}
          </Button>
          <Button variant="ghost" size="lg" onClick={props.onSkip}>
            {t("onboarding.stt.skip")}
          </Button>
          <Button
            variant="primary"
            size="lg"
            disabled={props.busy}
            onClick={save}
          >
            {t("onboarding.stt.save")}
            <ChevronRight className="h-4 w-4" />
          </Button>
        </>
      }
    >
      <div
        role="tablist"
        aria-label={t("settings.stt.mode_group")}
        className="grid w-full grid-cols-2 gap-1 rounded-[10px] border border-vx-border-subtle bg-vx-bg-subtle p-1"
      >
        <button
          type="button"
          role="tab"
          aria-selected={!isOffline}
          onClick={() => handleModeSwitch("cloud")}
          className={`inline-flex min-h-[38px] items-center justify-center gap-2 rounded-[8px] border px-3 py-1.5 text-xs font-medium transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-vx-accent-ember ${
            !isOffline
              ? "border-vx-border-default bg-vx-bg-elevated text-vx-text-primary shadow-vx-subtle"
              : "border-transparent text-vx-text-secondary hover:text-vx-text-primary"
          }`}
        >
          <Cloud className="h-4 w-4 shrink-0" aria-hidden="true" />
          <span className="truncate">{t("onboarding.stt.tab_cloud")}</span>
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={isOffline}
          onClick={() => handleModeSwitch("offline")}
          className={`inline-flex min-h-[38px] items-center justify-center gap-2 rounded-[8px] border px-3 py-1.5 text-xs font-medium transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-vx-accent-ember ${
            isOffline
              ? "border-vx-border-default bg-vx-bg-elevated text-vx-text-primary shadow-vx-subtle"
              : "border-transparent text-vx-text-secondary hover:text-vx-text-primary"
          }`}
        >
          <HardDrive className="h-4 w-4 shrink-0" aria-hidden="true" />
          <span className="truncate">{t("onboarding.stt.tab_offline")}</span>
        </button>
      </div>

      <div className="w-full rounded-[12px] border border-vx-border-subtle bg-vx-bg-surface p-4 sm:p-5 text-left">
        {!isOffline ? (
          <CloudSetup
            activeProvider={activeCloudProvider}
            apiKey={apiKey}
            apiKeySet={apiKeySet}
            customBaseUrl={customBaseUrl}
            baseUrlError={baseUrlError}
            sttModel={sttModel}
            modelOptions={modelOptions}
            selectedModelValue={selectedModelValue}
            customModelSelected={customModelSelected}
            sttLanguage={sttLanguage}
            status={cloudStatus}
            canTest={canTestCloud}
            t={t}
            onSelectProvider={handleSelectCloudProvider}
            onApiKeyChange={(value) => {
              if (error) setError("");
              props.onApiKeyChange(value);
            }}
            onCustomBaseUrlChange={(value) => {
              if (error) setError("");
              props.onCustomBaseUrlChange(value);
            }}
            onCustomBaseUrlBlur={() => setBaseUrlTouched(true)}
            onModelSelectChange={(value) => {
              if (value === CUSTOM_MODEL_OPTION) {
                setCustomModelSelected(true);
                return;
              }
              setCustomModelSelected(false);
              props.onModelIdChange(value);
            }}
            onCustomModelChange={props.onModelIdChange}
            onLanguageChange={props.onLanguageChange}
            onTest={() => void testCloud()}
          />
        ) : (
          <OfflineSetup
            platform={props.platform}
            platformSuffix={platformSuffix(props.platform)}
            sttLanguage={sttLanguage}
            binaryPath={whisperBinary}
            modelPath={whisperModel}
            threads={whisperThreads}
            status={whisperStatus}
            t={t}
            onReadyChange={setManagedOfflineReady}
            onLanguageChange={props.onLanguageChange}
            onThreadsChange={props.onThreadsChange}
            onPickBinary={() =>
              void pick("whisper_binary", props.onBinaryChange)
            }
            onPickModel={() => void pick("whisper_model", props.onModelChange)}
            onTest={() => void testWhisper()}
          />
        )}
      </div>

      <AiFormattingCard
        choice={aiFormat}
        canFollowCloud={canFollowCloud}
        cloudProviderName={activeCloudProvider.name}
        t={t}
        onChange={props.onAiFormatChange}
      />
    </StepShell>
  );
}

function validateWhisperSetup(binaryPath: string, modelPath: string, t: TFunc) {
  return !binaryPath.trim()
    ? t("onboarding.stt.offline.binary_required")
    : !modelPath.trim()
      ? t("onboarding.stt.offline.model_required")
      : "";
}

async function runStatus(
  setStatus: (status: TestStatus) => void,
  timerRef: { current: ReturnType<typeof setTimeout> | null },
  test: () => Promise<void>,
) {
  if (timerRef.current) {
    clearTimeout(timerRef.current);
    timerRef.current = null;
  }
  setStatus("testing");
  try {
    await test();
    setStatus("ok");
  } catch (e: unknown) {
    setStatus(
      ["SttApiKeyInvalid", "SttModelNotFound", "SttEngineError"].includes(
        errorCode(e) ?? "",
      )
        ? "fail"
        : "err",
    );
  } finally {
    timerRef.current = setTimeout(() => {
      setStatus("idle");
      timerRef.current = null;
    }, 3000);
  }
}

function CloudSetup({
  activeProvider,
  apiKey,
  apiKeySet,
  customBaseUrl,
  baseUrlError,
  sttModel,
  modelOptions,
  selectedModelValue,
  customModelSelected,
  sttLanguage,
  status,
  canTest,
  t,
  onSelectProvider,
  onApiKeyChange,
  onCustomBaseUrlChange,
  onCustomBaseUrlBlur,
  onModelSelectChange,
  onCustomModelChange,
  onLanguageChange,
  onTest,
}: {
  activeProvider: SttProviderInfo;
  apiKey: string;
  apiKeySet: boolean;
  customBaseUrl: string;
  baseUrlError: string | null;
  sttModel: string;
  modelOptions: Array<{ value: string; label: string }>;
  selectedModelValue: string;
  customModelSelected: boolean;
  sttLanguage: string;
  status: TestStatus;
  canTest: boolean;
  t: TFunc;
  onSelectProvider: (provider: SttProviderInfo) => void;
  onApiKeyChange: (value: string) => void;
  onCustomBaseUrlChange: (value: string) => void;
  onCustomBaseUrlBlur: () => void;
  onModelSelectChange: (value: string) => void;
  onCustomModelChange: (value: string) => void;
  onLanguageChange: (language: string) => void;
  onTest: () => void;
}) {
  const apiKeyLabel = t("settings.stt.provider_api_key", {
    provider: activeProvider.name,
  });
  const consoleUrl = activeProvider.consoleUrl;

  return (
    <div className="flex flex-col gap-3.5">
      <div className="flex flex-wrap gap-1.5" role="group" aria-label={t("settings.stt.provider_label")}>
        {CLOUD_PROVIDERS.map((provider) => {
          const active = provider.id === activeProvider.id;
          return (
            <button
              key={provider.id}
              type="button"
              aria-pressed={active}
              onClick={() => onSelectProvider(provider)}
              className={`inline-flex min-h-[34px] items-center gap-1.5 rounded-[8px] border px-2.5 py-1.5 text-xs font-medium transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-vx-accent-ember ${
                active
                  ? "border-vx-accent-ember bg-vx-accent-ember-soft/60 text-vx-text-primary"
                  : "border-vx-border-subtle bg-vx-bg-subtle text-vx-text-secondary hover:border-vx-border-default hover:text-vx-text-primary"
              }`}
            >
              <span>{provider.name}</span>
              {provider.tier === "free_recommended" && (
                <StatusBadge
                  tone="ember"
                  label={t("onboarding.stt.recommended")}
                />
              )}
            </button>
          );
        })}
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2">
        <StatusBadge
          tone={
            activeProvider.tier === "free_recommended" ? "ember" : "neutral"
          }
          label={t(`settings.stt.tier.${activeProvider.tier}`)}
        />
        <div className="flex flex-wrap items-center gap-3">
          {apiKeySet && (
            <StatusBadge tone="success">
              {t("onboarding.stt.existing_key_saved")}
            </StatusBadge>
          )}
          {consoleUrl && (
            <button
              type="button"
              onClick={() => void openUrl(consoleUrl)}
              className="inline-flex items-center gap-1 rounded-[4px] text-xs font-medium text-vx-text-secondary transition-colors hover:text-vx-text-primary focus:outline-none focus-visible:ring-2 focus-visible:ring-vx-accent-ember"
            >
              <span>{t("settings.stt.open_console")}</span>
              <ExternalLink className="h-3 w-3 shrink-0" aria-hidden="true" />
            </button>
          )}
        </div>
      </div>

      {activeProvider.requiresBaseUrl && (
        <div className="flex flex-col gap-1">
          <Input
            label={t("settings.stt.base_url")}
            type="url"
            placeholder={t("settings.stt.base_url_placeholder")}
            value={customBaseUrl}
            onChange={(e) => onCustomBaseUrlChange(e.target.value)}
            onBlur={onCustomBaseUrlBlur}
            aria-invalid={Boolean(baseUrlError)}
            className={
              baseUrlError
                ? "border-vx-semantic-error focus:border-vx-semantic-error focus:ring-vx-semantic-error"
                : ""
            }
            hint={!baseUrlError ? t("settings.stt.base_url_hint") : undefined}
          />
          {baseUrlError && (
            <p role="alert" className="text-xs text-vx-semantic-error">
              {baseUrlError}
            </p>
          )}
        </div>
      )}

      <Input
        autoFocus={!activeProvider.requiresBaseUrl}
        label={apiKeyLabel}
        type="password"
        showPasswordToggle
        placeholder={
          apiKeySet
            ? t("settings.stt.api_key_saved_placeholder")
            : (activeProvider.keyPlaceholder ?? "")
        }
        value={apiKey}
        onChange={(e) => onApiKeyChange(e.target.value)}
      />

      <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
        {modelOptions.length > 0 ? (
          <div className="flex flex-col gap-2">
            <Select
              label={t("settings.stt.model_label")}
              aria-label={t("settings.stt.model_label")}
              options={modelOptions}
              value={selectedModelValue}
              onChange={(e) => onModelSelectChange(e.target.value)}
            />
            {customModelSelected && (
              <Input
                aria-label={t("settings.stt.model_custom_placeholder")}
                placeholder={t("settings.stt.model_custom_placeholder")}
                value={sttModel}
                onChange={(e) => onCustomModelChange(e.target.value)}
              />
            )}
          </div>
        ) : (
          <Input
            label={t("settings.stt.model_label")}
            placeholder={t("settings.stt.model_custom_placeholder")}
            value={sttModel}
            onChange={(e) => onCustomModelChange(e.target.value)}
          />
        )}

        <LanguageSelect
          label={t("onboarding.stt.language")}
          value={sttLanguage}
          includeAuto={true}
          onChange={onLanguageChange}
        />
      </div>

      <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
        <span className="text-xs text-vx-text-secondary">
          {t("settings.stt.api_key_hint")}
        </span>
        <StatusButton
          status={status}
          idleLabel={t("onboarding.stt.test")}
          okLabel={t("onboarding.stt.test_ok")}
          failLabel={t("onboarding.stt.groq.test_fail")}
          errLabel={t("onboarding.stt.test_err")}
          testingLabel={t("onboarding.stt.testing")}
          onClick={onTest}
          disabled={!canTest}
        />
      </div>
    </div>
  );
}

function AiFormattingCard({
  choice,
  canFollowCloud,
  cloudProviderName,
  t,
  onChange,
}: {
  choice: AiFormatChoice;
  canFollowCloud: boolean;
  cloudProviderName: string;
  t: TFunc;
  onChange: (choice: AiFormatChoice) => void;
}) {
  const cloudLabel = canFollowCloud
    ? t("onboarding.stt.ai_format_cloud").replace("Groq", cloudProviderName)
    : t("onboarding.stt.ai_format_cloud");
  const reuseNote = t("onboarding.stt.ai_format_reuse_note").replace(
    "Groq",
    cloudProviderName,
  );

  const options: ReadonlyArray<{
    id: AiFormatChoice;
    label: string;
    disabled?: boolean;
  }> = [
    { id: "off", label: t("onboarding.stt.ai_format_off") },
    { id: "cloud", label: cloudLabel, disabled: !canFollowCloud },
    { id: "rule_based", label: t("onboarding.stt.ai_format_rules") },
    { id: "later", label: t("onboarding.stt.skip") },
  ];

  return (
    <section
      aria-label={t("onboarding.stt.ai_format_title")}
      className="flex w-full flex-col gap-3 rounded-[12px] border border-vx-border-subtle bg-vx-bg-surface p-4 text-left"
    >
      <div className="flex items-start gap-2">
        <Sparkles
          className="mt-0.5 h-4 w-4 shrink-0 text-vx-accent-ember"
          aria-hidden="true"
        />
        <div className="min-w-0">
          <h2 className="text-sm font-medium text-vx-text-primary">
            {t("onboarding.stt.ai_format_title")}
          </h2>
          <p className="mt-0.5 text-xs text-vx-text-secondary">
            {t("onboarding.stt.ai_format_desc")}
          </p>
        </div>
      </div>

      <div
        role="radiogroup"
        aria-label={t("onboarding.stt.ai_format_title")}
        className="grid grid-cols-1 gap-2 sm:grid-cols-2"
      >
        {options.map((opt) => {
          const checked = choice === opt.id;
          return (
            <button
              key={opt.id}
              type="button"
              role="radio"
              aria-checked={checked}
              disabled={opt.disabled}
              onClick={() => onChange(opt.id)}
              className={`flex min-h-[38px] items-center gap-2 rounded-[8px] border px-3 py-2 text-left text-xs font-medium transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-vx-accent-ember disabled:cursor-not-allowed disabled:opacity-45 ${
                checked
                  ? "border-vx-accent-ember bg-vx-accent-ember-soft/60 text-vx-text-primary"
                  : "border-vx-border-subtle bg-vx-bg-subtle text-vx-text-secondary hover:border-vx-border-default hover:text-vx-text-primary"
              }`}
            >
              <span
                aria-hidden="true"
                className={`flex h-3.5 w-3.5 shrink-0 items-center justify-center rounded-full border ${
                  checked
                    ? "border-vx-accent-ember bg-vx-accent-ember"
                    : "border-vx-border-strong bg-transparent"
                }`}
              >
                {checked && (
                  <span className="h-1.5 w-1.5 rounded-full bg-vx-stone-0" />
                )}
              </span>
              <span className="truncate">{opt.label}</span>
            </button>
          );
        })}
      </div>

      {choice === "cloud" && canFollowCloud && (
        <p className="text-xs text-vx-text-secondary">{reuseNote}</p>
      )}
    </section>
  );
}

/** Windows wording is the fallback for an unknown platform, matching the
 *  pre-change text. */
function platformSuffix(platform: string | undefined): string {
  if (platform === "macos") return "_mac";
  if (platform === "linux") return "_linux";
  return "_windows";
}

function OfflineSetup({
  platform,
  platformSuffix,
  sttLanguage,
  binaryPath,
  modelPath,
  threads,
  status,
  t,
  onReadyChange,
  onLanguageChange,
  onThreadsChange,
  onPickBinary,
  onPickModel,
  onTest,
}: {
  platform?: string;
  platformSuffix: string;
  sttLanguage: string;
  binaryPath: string;
  modelPath: string;
  threads: number;
  status: TestStatus;
  t: TFunc;
  onReadyChange: (ready: boolean) => void;
  onLanguageChange: (language: string) => void;
  onThreadsChange: (value: number) => void;
  onPickBinary: () => void;
  onPickModel: () => void;
  onTest: () => void;
}) {
  return (
    <div className="flex flex-col gap-4">
      <OfflineModelManager
        compact
        platform={platform}
        onReadyChange={onReadyChange}
        byoChildren={
          <div className="flex flex-col gap-3">
            <div className="grid gap-3 md:grid-cols-2">
              <PathPickerField
                label={t("onboarding.stt.offline.binary")}
                placeholder={t("settings.stt.binary_placeholder")}
                value={binaryPath}
                onBrowse={onPickBinary}
                browseLabel={t("onboarding.stt.offline.browse_binary")}
                hint={t(`onboarding.stt.offline.binary_hint${platformSuffix}`)}
              />
              <PathPickerField
                label={t("onboarding.stt.offline.model")}
                placeholder={t("settings.stt.model_placeholder")}
                value={modelPath}
                onBrowse={onPickModel}
                browseLabel={t("onboarding.stt.offline.browse_model")}
                hint={t(`onboarding.stt.offline.model_hint${platformSuffix}`)}
              />
            </div>

            <div className="flex flex-wrap items-center justify-end gap-2.5">
              <StatusButton
                status={status}
                idleLabel={t("onboarding.stt.offline.test")}
                okLabel={t("onboarding.stt.offline.test_ok")}
                failLabel={t("onboarding.stt.offline.test_fail")}
                errLabel={t("onboarding.stt.test_err")}
                testingLabel={t("onboarding.stt.testing")}
                onClick={onTest}
                disabled={
                  status === "testing" || !binaryPath.trim() || !modelPath.trim()
                }
              />
            </div>

            <details className="rounded-[10px] border border-vx-border-subtle bg-vx-bg-subtle/60 px-3.5 py-2.5">
              <summary className="cursor-pointer select-none text-xs font-medium text-vx-text-secondary hover:text-vx-text-primary">
                {t("onboarding.stt.offline.guide_summary")}
              </summary>
              <div className="mt-3 flex flex-col gap-3">
                <InstructionBlock
                  icon={<Download className="h-4 w-4" />}
                  title={t("onboarding.stt.offline.no_cmake_title")}
                  body={t(`onboarding.stt.offline.no_cmake_body${platformSuffix}`)}
                  actions={[
                    {
                      label: t("onboarding.stt.offline.open_releases"),
                      url: WHISPER_RELEASES_URL,
                    },
                  ]}
                />
                <InstructionBlock
                  icon={<Terminal className="h-4 w-4" />}
                  title={t("onboarding.stt.offline.cmake_title")}
                  body={t(`onboarding.stt.offline.cmake_body${platformSuffix}`)}
                  actions={[
                    {
                      label: t("onboarding.stt.offline.open_source"),
                      url: WHISPER_SOURCE_URL,
                    },
                  ]}
                >
                  <CodeBlock
                    lines={[
                      "git clone https://github.com/ggml-org/whisper.cpp.git",
                      "cd whisper.cpp",
                      "cmake -B build",
                      "cmake --build build -j --config Release",
                    ]}
                  />
                </InstructionBlock>
                <InstructionBlock
                  icon={<Cpu className="h-4 w-4" />}
                  title={t("onboarding.stt.offline.model_title")}
                  body={t("onboarding.stt.offline.model_body")}
                  actions={[
                    {
                      label: t("onboarding.stt.offline.open_models"),
                      url: WHISPER_MODELS_URL,
                    },
                  ]}
                >
                  <ModelGuide t={t} />
                </InstructionBlock>
                <InstructionBlock
                  icon={<FolderOpen className="h-4 w-4" />}
                  title={t("onboarding.stt.offline.path_title")}
                  body={t("onboarding.stt.offline.path_body")}
                >
                  <GuideList
                    items={[
                      t(`onboarding.stt.offline.path_step1${platformSuffix}`),
                      t("onboarding.stt.offline.path_step2"),
                      t("onboarding.stt.offline.path_step3"),
                    ]}
                  />
                </InstructionBlock>
              </div>
            </details>
          </div>
        }
      />

      <div className="flex flex-wrap items-end gap-3">
        <LanguageSelect
          label={t("onboarding.stt.language")}
          value={sttLanguage}
          includeAuto={true}
          onChange={onLanguageChange}
          className="w-full sm:w-52"
        />
        <Input
          label={t("onboarding.stt.offline.threads")}
          type="number"
          min={1}
          max={32}
          value={threads}
          onChange={(e) =>
            onThreadsChange(clampWhisperThreads(e.target.value))
          }
          className="w-24"
        />
      </div>

      <p className="text-xs leading-relaxed text-vx-text-secondary">
        {t("onboarding.stt.offline.full_offline_note")}
      </p>
    </div>
  );
}

function PathPickerField({
  label,
  placeholder,
  value,
  hint,
  browseLabel,
  autoFocus,
  onBrowse,
}: {
  label: string;
  placeholder: string;
  value: string;
  hint: string;
  browseLabel: string;
  autoFocus?: boolean;
  onBrowse: () => void;
}) {
  return (
    <div className="grid grid-cols-1 items-start gap-2 sm:grid-cols-[minmax(0,1fr)_auto]">
      <Input
        autoFocus={autoFocus}
        label={label}
        placeholder={placeholder}
        value={value}
        readOnly
        hint={hint}
      />
      <Button
        variant="secondary"
        size="md"
        type="button"
        className="whitespace-nowrap sm:mt-6"
        onClick={onBrowse}
      >
        <FolderOpen className="h-3.5 w-3.5" />
        {browseLabel}
      </Button>
    </div>
  );
}

function InstructionBlock({
  icon,
  title,
  body,
  actions,
  children,
}: {
  icon: ReactNode;
  title: string;
  body: string;
  actions?: Array<{ label: string; url: string }>;
  children?: ReactNode;
}) {
  return (
    <div className="rounded-[8px] border border-vx-border-subtle bg-vx-bg-surface p-3.5">
      <div className="flex items-start gap-2.5">
        <span className="mt-0.5 text-vx-accent-ember">{icon}</span>
        <div className="min-w-0 flex-1">
          <h3 className="text-xs font-semibold text-vx-text-primary">
            {title}
          </h3>
          <p className="mt-1 text-xs leading-relaxed text-vx-text-muted">
            {body}
          </p>
          {children && <div className="mt-2.5">{children}</div>}
          {actions && (
            <div className="mt-2.5 flex flex-wrap gap-2">
              {actions.map((action) => (
                <Button
                  key={action.url}
                  variant="secondary"
                  size="sm"
                  type="button"
                  onClick={() => void openUrl(action.url)}
                >
                  <ExternalLink className="h-3.5 w-3.5" />
                  {action.label}
                </Button>
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

function GuideList({ items }: { items: string[] }) {
  return (
    <ol className="flex flex-col gap-2">
      {items.map((item, index) => (
        <li key={item} className="flex gap-2.5 text-xs leading-relaxed">
          <span className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full bg-vx-accent-ember-soft font-mono text-[11px] font-semibold text-vx-accent-ember">
            {index + 1}
          </span>
          <span className="text-vx-text-secondary">{item}</span>
        </li>
      ))}
    </ol>
  );
}

function CodeBlock({ lines }: { lines: string[] }) {
  return (
    <pre className="overflow-x-auto rounded-[6px] bg-vx-bg-subtle p-2.5 font-mono text-[11px] leading-relaxed text-vx-text-secondary">
      {lines.join("\n")}
    </pre>
  );
}

function ModelGuide({ t }: { t: TFunc }) {
  return (
    <div className="grid gap-1.5">
      {[
        ["tiny", t("onboarding.stt.offline.model_tiny")],
        ["base", t("onboarding.stt.offline.model_base")],
        ["small", t("onboarding.stt.offline.model_small")],
      ].map(([name, desc]) => (
        <div key={name} className="grid grid-cols-[64px_1fr] gap-2.5 text-xs">
          <span className="rounded-[4px] bg-vx-bg-subtle px-2 py-1 font-mono text-vx-text-primary">
            {name}
          </span>
          <span className="py-1 text-vx-text-muted">{desc}</span>
        </div>
      ))}
    </div>
  );
}

function StatusButton({
  status,
  idleLabel,
  okLabel,
  failLabel,
  errLabel,
  testingLabel,
  ...rest
}: {
  status: TestStatus;
  idleLabel: string;
  okLabel: string;
  failLabel: string;
  errLabel: string;
  testingLabel: string;
} & ButtonHTMLAttributes<HTMLButtonElement>) {
  const label =
    status === "testing"
      ? testingLabel
      : status === "ok"
        ? okLabel
        : status === "fail"
          ? failLabel
          : status === "err"
            ? errLabel
            : idleLabel;

  const toneClass =
    status === "ok"
      ? "border-vx-semantic-success/40 bg-vx-semantic-success-soft text-vx-semantic-success"
      : status === "fail"
        ? "border-vx-semantic-error/40 bg-vx-semantic-error-soft text-vx-semantic-error"
        : status === "err"
          ? "border-vx-semantic-warning/40 bg-vx-semantic-warning-soft text-vx-semantic-warning"
          : status === "testing"
            ? "border-vx-accent-ember/40 bg-vx-accent-ember-soft text-vx-accent-ember"
            : "border-vx-border-default bg-vx-bg-subtle text-vx-text-primary hover:bg-vx-bg-elevated";

  return (
    <button
      type="button"
      className={`inline-flex h-9 items-center justify-center gap-2 rounded-[8px] border px-3.5 text-[13px] font-medium transition-colors duration-150 disabled:cursor-not-allowed disabled:opacity-50 focus:outline-none focus-visible:ring-2 focus-visible:ring-vx-accent-ember ${toneClass}`}
      {...rest}
    >
      {status === "testing" ? (
        <Loader2 className="h-3.5 w-3.5 animate-spin motion-reduce:animate-none" />
      ) : status === "ok" ? (
        <Check className="h-3.5 w-3.5" />
      ) : status === "fail" || status === "err" ? (
        <XCircle className="h-3.5 w-3.5" />
      ) : null}
      {label}
    </button>
  );
}
