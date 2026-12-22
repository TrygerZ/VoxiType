import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Check,
  Cloud,
  ExternalLink,
  FolderOpen,
  HardDrive,
  Loader2,
  XCircle,
} from "lucide-react";

import { useDebouncedApiKey } from "../../hooks/useDebouncedApiKey";
import { debounce } from "../../lib/debounce";
import { invokeAction } from "../../lib/invokeAction";
import { type Translate, useT } from "../../lib/i18n";
import {
  type ApiBaseUrlValidation,
  STT_PROVIDERS,
  type SttProviderInfo,
  getSttProvider,
  validateApiBaseUrl,
} from "../../lib/providers";
import {
  clampWhisperThreads,
  getBooleanSetting,
  getNumberSetting,
  getStringSetting,
} from "../../lib/settingsGuards";
import {
  errorCode,
  formatTauriError,
  openUrl,
  pickSetupFile,
  testSttProvider,
  testWhisperCpp,
} from "../../lib/tauri";
import { useSettingsStore } from "../../stores/settingsStore";
import type { SttEngineId } from "../../types/app";
import { Button } from "../ui/Button";
import { Input } from "../ui/Input";
import { LanguageSelect } from "../ui/LanguageSelect";
import { Select } from "../ui/Select";
import { StatusBadge } from "../ui/StatusBadge";
import { Switch } from "../ui/Switch";
import { toast } from "../ui/Toast";
import { OfflineModelManager } from "./OfflineModelManager";
import { SettingsGroup, SettingsHeader, SettingsRow } from "./SettingsLayout";

type TestStatus = "idle" | "testing" | "ok" | "fail" | "err";

const FIELD_DEBOUNCE_MS = 600;
const CUSTOM_MODEL_OPTION = "__custom__";
const CLOUD_PROVIDERS = STT_PROVIDERS.filter((provider) => !provider.isOffline);
const DEFAULT_CLOUD_PROVIDER = CLOUD_PROVIDERS[0];

function resolveActiveCloudProvider(engine: string): SttProviderInfo {
  const matched = getSttProvider(engine);
  if (matched && !matched.isOffline) return matched;
  return DEFAULT_CLOUD_PROVIDER;
}

function getBaseUrlErrorMessage(
  t: Translate,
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

export function STTTab() {
  const t = useT();
  const settings = useSettingsStore((s) => s.settings);
  const update = useSettingsStore((s) => s.update);
  const updateWhisperPaths = useSettingsStore((s) => s.updateWhisperPaths);

  const engine = getStringSetting(settings.stt_engine, "groq");
  const isOffline = engine === "whisper_cpp";
  const activeCloudProvider = resolveActiveCloudProvider(engine);

  const lastCloudProviderRef = useRef<SttEngineId>(activeCloudProvider.id);
  if (!isOffline) {
    lastCloudProviderRef.current = activeCloudProvider.id;
  }

  const language = getStringSetting(settings.stt_language, "auto");
  const hotwordsOnAutoAll = getBooleanSetting(settings.hotwords_on_auto_all, false);
  const storedModel = getStringSetting(
    settings.stt_model,
    activeCloudProvider.defaultModel,
  );
  const storedCustomBaseUrl = getStringSetting(settings.custom_stt_base_url, "");
  const whisperBinary = getStringSetting(settings.whisper_cpp_binary_path, "");
  const whisperModel = getStringSetting(settings.whisper_cpp_model_path, "");
  const whisperThreads = getNumberSetting(settings.whisper_cpp_threads, 4);

  const apiKeySetting = activeCloudProvider.apiKeySetting ?? "groq_api_key";
  const storedApiKey = getStringSetting(settings[apiKeySetting], "");
  const isApiKeySet = settings[`${apiKeySetting}_set`] === true;

  const { localKey, onKeyChange } = useDebouncedApiKey(
    storedApiKey,
    update,
    t("settings.stt.saved"),
    apiKeySetting,
  );

  const [cloudStatus, setCloudStatus] = useState<TestStatus>("idle");
  const [whisperStatus, setWhisperStatus] = useState<TestStatus>("idle");
  const cloudTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const whisperTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const [localBaseUrl, setLocalBaseUrl] = useState(storedCustomBaseUrl);
  const [baseUrlTouched, setBaseUrlTouched] = useState(false);

  const presetIds = useMemo(
    () => new Set(activeCloudProvider.models.map((m) => m.id)),
    [activeCloudProvider],
  );
  const [customModelSelected, setCustomModelSelected] = useState(
    () =>
      Boolean(activeCloudProvider.supportsCustomModel) &&
      activeCloudProvider.models.length > 0 &&
      Boolean(storedModel) &&
      !presetIds.has(storedModel),
  );
  const [localModel, setLocalModel] = useState(
    storedModel || activeCloudProvider.defaultModel,
  );

  useEffect(() => {
    setLocalBaseUrl(storedCustomBaseUrl);
  }, [storedCustomBaseUrl]);

  useEffect(() => {
    const resolved = storedModel || activeCloudProvider.defaultModel;
    setLocalModel(resolved);
    setCustomModelSelected(
      Boolean(activeCloudProvider.supportsCustomModel) &&
        activeCloudProvider.models.length > 0 &&
        Boolean(resolved) &&
        !presetIds.has(resolved),
    );
  }, [activeCloudProvider, presetIds, storedModel]);

  useEffect(() => {
    return () => {
      if (cloudTimerRef.current) clearTimeout(cloudTimerRef.current);
      if (whisperTimerRef.current) clearTimeout(whisperTimerRef.current);
    };
  }, []);

  const debouncedSaveBaseUrl = useMemo(
    () =>
      debounce((value: string) => {
        void invokeAction(() => update("custom_stt_base_url", value));
      }, FIELD_DEBOUNCE_MS),
    [update],
  );

  const debouncedSaveModel = useMemo(
    () =>
      debounce((value: string) => {
        void invokeAction(() => update("stt_model", value));
      }, FIELD_DEBOUNCE_MS),
    [update],
  );

  useEffect(() => {
    return () => {
      debouncedSaveBaseUrl.flush();
      debouncedSaveModel.flush();
    };
  }, [debouncedSaveBaseUrl, debouncedSaveModel]);

  const baseUrlValidation = validateApiBaseUrl(localBaseUrl, false);
  const showBaseUrlError =
    activeCloudProvider.requiresBaseUrl &&
    (baseUrlTouched || localBaseUrl.trim().length > 0) &&
    baseUrlValidation !== "ok";
  const baseUrlError = showBaseUrlError
    ? getBaseUrlErrorMessage(t, baseUrlValidation)
    : null;

  const handleModeSwitch = (mode: "cloud" | "offline") => {
    if (mode === "offline") {
      if (isOffline) return;
      void invokeAction(() => update("stt_engine", "whisper_cpp"));
      return;
    }
    if (!isOffline) return;
    void invokeAction(() => update("stt_engine", lastCloudProviderRef.current));
  };

  const handleSelectCloudProvider = (provider: SttProviderInfo) => {
    if (provider.id === activeCloudProvider.id && !isOffline) return;
    debouncedSaveBaseUrl.flush();
    debouncedSaveModel.flush();
    setCloudStatus("idle");
    setBaseUrlTouched(false);
    void invokeAction(async () => {
      await update("stt_engine", provider.id);
      if (provider.defaultModel) {
        await update("stt_model", provider.defaultModel);
      }
    });
  };

  const handleBaseUrlChange = (value: string) => {
    setLocalBaseUrl(value);
    const trimmed = value.trim();
    if (validateApiBaseUrl(trimmed, false) === "ok") {
      debouncedSaveBaseUrl(trimmed);
    } else {
      debouncedSaveBaseUrl.cancel();
    }
  };

  const handleBaseUrlBlur = () => {
    setBaseUrlTouched(true);
    if (validateApiBaseUrl(localBaseUrl, false) === "ok") {
      debouncedSaveBaseUrl.flush();
    }
  };

  const handleModelSelectChange = (value: string) => {
    if (value === CUSTOM_MODEL_OPTION) {
      setCustomModelSelected(true);
      return;
    }
    setCustomModelSelected(false);
    setLocalModel(value);
    debouncedSaveModel.cancel();
    void invokeAction(() => update("stt_model", value));
  };

  const handleCustomModelChange = (value: string) => {
    setLocalModel(value);
    if (value.trim()) {
      debouncedSaveModel(value.trim());
    } else {
      debouncedSaveModel.cancel();
    }
  };

  const effectiveModel =
    localModel.trim() || activeCloudProvider.defaultModel || "";

  const canTestCloud =
    cloudStatus !== "testing" &&
    (!activeCloudProvider.requiresBaseUrl || baseUrlValidation === "ok") &&
    (activeCloudProvider.id === "custom_openai" ||
      Boolean(localKey.trim() || isApiKeySet));

  const handleTestCloud = async () => {
    if (activeCloudProvider.requiresBaseUrl && baseUrlValidation !== "ok") {
      setBaseUrlTouched(true);
      return;
    }
    if (!canTestCloud) return;
    await runStatus(setCloudStatus, cloudTimerRef, async () => {
      await testSttProvider({
        provider: activeCloudProvider.id,
        apiKey: localKey.trim() || null,
        baseUrl: activeCloudProvider.requiresBaseUrl
          ? localBaseUrl.trim() || null
          : null,
        model: effectiveModel || null,
      });
      toast(t("settings.stt.connected"));
    });
  };

  const handleTestWhisper = async () => {
    if (!whisperBinary.trim() || !whisperModel.trim()) return;
    await runStatus(setWhisperStatus, whisperTimerRef, async () => {
      await testWhisperCpp(
        whisperBinary.trim(),
        whisperModel.trim(),
        language,
        whisperThreads,
      );
      toast(t("settings.stt.ready"));
    });
  };

  // Whisper paths are only writable via the picker-gated backend command;
  // the backend refuses any path not returned by the native dialog.
  const handlePickBinary = async () => {
    await invokeAction(async () => {
      const file = await pickSetupFile("whisper_binary");
      if (file) await updateWhisperPaths(file, null);
    });
  };

  const handlePickModel = async () => {
    await invokeAction(async () => {
      const file = await pickSetupFile("whisper_model");
      if (file) await updateWhisperPaths(null, file);
    });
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
    : presetIds.has(localModel)
      ? localModel
      : activeCloudProvider.defaultModel;

  return (
    <div>
      <SettingsHeader
        title={t("settings.stt.title")}
        description={t("settings.stt.desc")}
      />

      <SettingsGroup title={t("settings.stt.mode_group")}>
        <div className="px-4 py-3.5">
          <div className="grid grid-cols-2 gap-1 rounded-[8px] border border-vx-border-subtle bg-vx-bg-subtle p-1">
            <button
              type="button"
              aria-pressed={!isOffline}
              onClick={() => handleModeSwitch("cloud")}
              className={`inline-flex min-h-[36px] items-center justify-center gap-1.5 rounded-[6px] border px-3 py-1.5 text-xs font-medium transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-vx-accent-ember ${
                !isOffline
                  ? "border-vx-border-default bg-vx-bg-elevated text-vx-text-primary shadow-vx-subtle"
                  : "border-transparent text-vx-text-secondary hover:text-vx-text-primary"
              }`}
            >
              <Cloud className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              <span>{t("settings.stt.mode_cloud")}</span>
            </button>
            <button
              type="button"
              aria-pressed={isOffline}
              onClick={() => handleModeSwitch("offline")}
              className={`inline-flex min-h-[36px] items-center justify-center gap-1.5 rounded-[6px] border px-3 py-1.5 text-xs font-medium transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-vx-accent-ember ${
                isOffline
                  ? "border-vx-border-default bg-vx-bg-elevated text-vx-text-primary shadow-vx-subtle"
                  : "border-transparent text-vx-text-secondary hover:text-vx-text-primary"
              }`}
            >
              <HardDrive className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              <span>{t("settings.stt.mode_offline")}</span>
            </button>
          </div>
        </div>
      </SettingsGroup>

      {isOffline ? (
        <SettingsGroup title={t("settings.stt.offline_group")}>
          <div className="flex flex-col gap-4 px-4 py-4">
            <OfflineModelManager
              byoChildren={
                <div className="flex flex-col gap-3">
                  <PathPickerField
                    label={t("settings.stt.binary_path")}
                    placeholder={t("settings.stt.binary_placeholder")}
                    value={whisperBinary}
                    onBrowse={handlePickBinary}
                    browseLabel={t("settings.stt.browse")}
                    hint={t("settings.stt.binary_hint")}
                  />
                  <PathPickerField
                    label={t("settings.stt.model_path")}
                    placeholder={t("settings.stt.model_placeholder")}
                    value={whisperModel}
                    onBrowse={handlePickModel}
                    browseLabel={t("settings.stt.browse")}
                    hint={t("settings.stt.model_hint")}
                  />
                  <div className="flex flex-wrap items-center justify-end gap-2.5 pt-1">
                    <TestStatusBadge
                      status={whisperStatus}
                      okLabel={t("settings.stt.ready")}
                      failLabel={t("settings.stt.check_setup")}
                      errLabel={t("settings.stt.test_fail")}
                      testingLabel={t("settings.stt.testing")}
                    />
                    <Button
                      variant="secondary"
                      size="sm"
                      onClick={handleTestWhisper}
                      disabled={
                        whisperStatus === "testing" ||
                        !whisperBinary.trim() ||
                        !whisperModel.trim()
                      }
                    >
                      {t("settings.stt.test_offline")}
                    </Button>
                  </div>
                </div>
              }
            />
            <Input
              label={t("settings.stt.threads")}
              type="number"
              min={1}
              max={32}
              value={whisperThreads}
              onChange={(e) =>
                void invokeAction(() =>
                  update(
                    "whisper_cpp_threads",
                    clampWhisperThreads(e.target.value),
                  ),
                )
              }
            />
          </div>
        </SettingsGroup>
      ) : (
        <SettingsGroup title={t("settings.stt.provider_label")}>
          <div className="flex flex-col gap-4 px-4 py-4">
            <div className="flex flex-wrap gap-1.5">
              {CLOUD_PROVIDERS.map((provider) => {
                const active = provider.id === activeCloudProvider.id;
                return (
                  <button
                    key={provider.id}
                    type="button"
                    aria-pressed={active}
                    onClick={() => handleSelectCloudProvider(provider)}
                    className={`inline-flex min-h-[34px] items-center gap-1.5 rounded-[8px] border px-2.5 py-1.5 text-xs font-medium transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-vx-accent-ember ${
                      active
                        ? "border-vx-accent-ember bg-vx-accent-ember-soft/60 text-vx-text-primary"
                        : "border-vx-border-subtle bg-vx-bg-subtle text-vx-text-secondary hover:border-vx-border-default hover:text-vx-text-primary"
                    }`}
                  >
                    <span>{provider.name}</span>
                  </button>
                );
              })}
            </div>

            <div className="flex flex-wrap items-center justify-between gap-2">
              <StatusBadge
                tone={
                  activeCloudProvider.tier === "free_recommended"
                    ? "ember"
                    : "neutral"
                }
                label={t(`settings.stt.tier.${activeCloudProvider.tier}`)}
              />
              {activeCloudProvider.consoleUrl && (
                <button
                  type="button"
                  onClick={() =>
                    void invokeAction(() =>
                      openUrl(activeCloudProvider.consoleUrl!),
                    )
                  }
                  className="inline-flex items-center gap-1 rounded-[4px] text-xs font-medium text-vx-text-secondary transition-colors hover:text-vx-text-primary focus:outline-none focus-visible:ring-2 focus-visible:ring-vx-accent-ember"
                >
                  <span>{t("settings.stt.open_console")}</span>
                  <ExternalLink className="h-3 w-3 shrink-0" aria-hidden="true" />
                </button>
              )}
            </div>

            {activeCloudProvider.requiresBaseUrl && (
              <div className="flex flex-col gap-1">
                <Input
                  label={t("settings.stt.base_url")}
                  type="url"
                  placeholder={t("settings.stt.base_url_placeholder")}
                  value={localBaseUrl}
                  onChange={(e) => handleBaseUrlChange(e.target.value)}
                  onBlur={handleBaseUrlBlur}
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
              label={t("settings.stt.provider_api_key", {
                provider: activeCloudProvider.name,
              })}
              type="password"
              showPasswordToggle
              placeholder={
                isApiKeySet
                  ? t("settings.stt.api_key_saved_placeholder")
                  : (activeCloudProvider.keyPlaceholder ?? "")
              }
              value={localKey}
              onChange={(e) => onKeyChange(e.target.value)}
            />

            {modelOptions.length > 0 ? (
              <div className="flex flex-col gap-2.5">
                <Select
                  label={t("settings.stt.model_label")}
                  aria-label={t("settings.stt.model_label")}
                  options={modelOptions}
                  value={selectedModelValue}
                  onChange={(e) => handleModelSelectChange(e.target.value)}
                />
                {customModelSelected && (
                  <Input
                    aria-label={t("settings.stt.model_custom_placeholder")}
                    placeholder={t("settings.stt.model_custom_placeholder")}
                    value={localModel}
                    onChange={(e) => handleCustomModelChange(e.target.value)}
                    onBlur={() => debouncedSaveModel.flush()}
                  />
                )}
              </div>
            ) : (
              <Input
                label={t("settings.stt.model_label")}
                placeholder={t("settings.stt.model_custom_placeholder")}
                value={localModel}
                onChange={(e) => handleCustomModelChange(e.target.value)}
                onBlur={() => debouncedSaveModel.flush()}
              />
            )}

            <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
              <span className="text-xs text-vx-text-dim">
                {t("settings.stt.api_key_hint")}
              </span>
              <div className="flex flex-wrap items-center gap-2.5">
                <TestStatusBadge
                  status={cloudStatus}
                  okLabel={t("settings.stt.connected")}
                  failLabel={t("settings.stt.invalid_key")}
                  errLabel={t("settings.stt.conn_fail")}
                  testingLabel={t("settings.stt.testing")}
                />
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={handleTestCloud}
                  disabled={!canTestCloud}
                >
                  {t("settings.stt.test_connection")}
                </Button>
              </div>
            </div>
          </div>
        </SettingsGroup>
      )}

      <SettingsGroup title={t("settings.stt.language_group")}>
        <SettingsRow label={t("settings.stt.lang")}>
          <LanguageSelect
            ariaLabel={t("settings.stt.lang")}
            value={language}
            includeAuto={true}
            onChange={(nextLang) =>
              void invokeAction(() => update("stt_language", nextLang))
            }
            className="w-full sm:w-56"
          />
        </SettingsRow>

        {language === "auto" && (
          <div>
            <SettingsRow
              label={t("settings.stt.hotwords_on_auto")}
              description={t("settings.stt.hotwords_on_auto_desc")}
            >
              <Switch
                checked={hotwordsOnAutoAll}
                onChange={(checked) =>
                  void invokeAction(() => update("hotwords_on_auto_all", checked))
                }
                ariaLabel={t("settings.stt.hotwords_on_auto")}
              />
            </SettingsRow>
            {hotwordsOnAutoAll && (
              <div
                role="status"
                className="mx-4 mb-3.5 flex items-start gap-2 rounded-[8px] border border-vx-semantic-warning/30 bg-vx-semantic-warning-soft px-3 py-2 text-xs text-vx-semantic-warning"
              >
                <AlertTriangle
                  className="mt-0.5 h-3.5 w-3.5 shrink-0"
                  aria-hidden="true"
                />
                <span>{t("settings.stt.hotwords_on_auto_warning")}</span>
              </div>
            )}
          </div>
        )}
      </SettingsGroup>
    </div>
  );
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
    const code = errorCode(e);
    setStatus(
      code === "SttApiKeyInvalid" ||
        code === "SttModelNotFound" ||
        code === "SttEngineError"
        ? "fail"
        : "err",
    );
    toast(formatTauriError(e), "error");
  } finally {
    timerRef.current = setTimeout(() => {
      setStatus("idle");
      timerRef.current = null;
    }, 3000);
  }
}

function PathPickerField({
  label,
  placeholder,
  value,
  hint,
  browseLabel,
  onBrowse,
}: {
  label: string;
  placeholder: string;
  value: string;
  hint: string;
  browseLabel: string;
  onBrowse: () => void;
}) {
  return (
    <div className="grid grid-cols-1 items-start gap-2 sm:grid-cols-[minmax(0,1fr)_auto]">
      {/* Read-only by design: paths must come from the native dialog, so
          free-text entry is not offered (backend would reject it anyway). */}
      <Input
        label={label}
        placeholder={placeholder}
        value={value}
        readOnly
        hint={hint}
      />
      <Button
        type="button"
        variant="secondary"
        size="md"
        onClick={onBrowse}
        className="whitespace-nowrap sm:mt-6"
      >
        <FolderOpen className="h-4 w-4" />
        {browseLabel}
      </Button>
    </div>
  );
}

function TestStatusBadge({
  status,
  okLabel,
  failLabel,
  errLabel,
  testingLabel,
}: {
  status: TestStatus;
  okLabel: string;
  failLabel: string;
  errLabel: string;
  testingLabel: string;
}) {
  if (status === "idle") return null;
  if (status === "testing") {
    return (
      <StatusBadge tone="ember">
        <Loader2 className="h-3 w-3 animate-spin" />
        {testingLabel}
      </StatusBadge>
    );
  }
  if (status === "ok") {
    return (
      <StatusBadge tone="success">
        <Check className="h-3 w-3" />
        {okLabel}
      </StatusBadge>
    );
  }
  return (
    <StatusBadge tone={status === "fail" ? "error" : "warning"}>
      <XCircle className="h-3 w-3" />
      {status === "fail" ? failLabel : errLabel}
    </StatusBadge>
  );
}
