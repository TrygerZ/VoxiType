import { useState } from "react";

import { useT } from "../../lib/i18n";
import { invokeAction } from "../../lib/invokeAction";
import { getLlmPreset, getSttProvider } from "../../lib/providers";
import { getHotkeySetting } from "../../lib/settingsGuards";
import { formatTauriError, setHotkey } from "../../lib/tauri";
import { normalizeThemePreference } from "../../lib/theme";
import { usePlatform } from "../../lib/usePlatform";
import { useSettingsStore } from "../../stores/settingsStore";
import type { Settings, SttEngineId, ThemePreference } from "../../types/app";
import { formatAccelerator } from "../settings/HotkeyRecorder";
import { CompleteStep } from "./steps/CompleteStep";
import { DataDirectoryStep } from "./steps/DataDirectoryStep";
import { HotkeyStep } from "./steps/HotkeyStep";
import { MicrophoneStep } from "./steps/MicrophoneStep";
import { SmokeTestStep } from "./steps/SmokeTestStep";
import { SttSetupStep } from "./steps/SttSetupStep";
import { WelcomeStep } from "./steps/WelcomeStep";
import type { AiFormatChoice, Step, SttEngine } from "./types";
import { STEPS } from "./types";

interface OnboardingFlowProps {
  onComplete: () => void;
}

export function OnboardingFlow({ onComplete }: OnboardingFlowProps) {
  const t = useT();
  const settings = useSettingsStore((state) => state.settings);
  const update = useSettingsStore((state) => state.update);
  const updateWhisperPaths = useSettingsStore(
    (state) => state.updateWhisperPaths,
  );
  const loadSettings = useSettingsStore((state) => state.load);
  const [step, setStep] = useState<Step>(() =>
    initialStep(settings.onboarding_resume_step),
  );
  const [hadResumeStep] = useState(() =>
    Boolean(setting(settings.onboarding_resume_step, "")),
  );
  const [language, setLanguage] = useState(setting(settings.language, "en"));
  const [theme, setTheme] = useState<ThemePreference>(() =>
    normalizeThemePreference(settings.theme),
  );
  const [soundCues, setSoundCues] = useState(
    boolSetting(settings.sound_cues, false),
  );
  const [micDevice, setMicDevice] = useState(
    setting(settings.mic_device, ""),
  );
  const [sttEngine, setSttEngine] = useState<SttEngine>(() =>
    initialSttEngine(settings.stt_engine),
  );
  const [sttLanguage, setSttLanguage] = useState(
    setting(settings.stt_language, "auto"),
  );
  const [sttModel, setSttModel] = useState(() => {
    const initial = initialSttEngine(settings.stt_engine);
    const providerDefault = getSttProvider(initial)?.defaultModel ?? "";
    return setting(settings.stt_model, "") || providerDefault;
  });
  const [customBaseUrl, setCustomBaseUrl] = useState(
    setting(settings.custom_stt_base_url, ""),
  );
  const [apiKeys, setApiKeys] = useState<Partial<Record<SttEngineId, string>>>(
    {},
  );
  const [aiFormat, setAiFormat] = useState<AiFormatChoice>(() =>
    initialAiFormat(settings, initialSttEngine(settings.stt_engine)),
  );
  const [binary, setBinary] = useState(
    setting(settings.whisper_cpp_binary_path, ""),
  );
  const [model, setModel] = useState(
    setting(settings.whisper_cpp_model_path, ""),
  );
  const [threads, setThreads] = useState(
    numberSetting(settings.whisper_cpp_threads, 4),
  );
  const hotkey = getHotkeySetting(settings.hotkey, {
    key: "Ctrl+Space",
    mode: "ptt",
  });
  const [hotkeyKey, setHotkeyKey] = useState(hotkey.key);
  const [hotkeyMode, setHotkeyMode] = useState(hotkey.mode);
  const [error, setError] = useState("");
  const [hotkeyError, setHotkeyError] = useState("");
  const [busy, setBusy] = useState(false);
  const platform = usePlatform();
  const currentStepIdx = STEPS.indexOf(step);

  // Stored accelerators use the cross-platform "Super" token; macOS shows Cmd.
  const hotkeyDisplay = formatAccelerator(hotkeyKey, platform);
  const goTo = (next: Step) => {
    setError("");
    setHotkeyError("");
    setStep(next);
  };

  const finish = async () => {
    if (busy) return;
    setBusy(true);
    try {
      setError("");
      if (hadResumeStep || setting(settings.onboarding_resume_step, "")) {
        await update("onboarding_resume_step", "");
      }
      await update("onboarding_completed", true);
      onComplete();
    } catch (e: unknown) {
      setError(formatTauriError(e));
    } finally {
      setBusy(false);
    }
  };

  const persistQuickSetting = async <T,>(
    key: string,
    next: T,
    prev: T,
    setter: (value: T) => void,
  ) => {
    setter(next);
    const ok = await invokeAction(() => update(key, next));
    if (!ok) setter(prev);
  };

  const saveWelcomePreferences = async () => {
    if (busy) return;
    setBusy(true);
    try {
      setError("");
      await update("language", language);
      await update("theme", theme);
      await update("sound_cues", soundCues);
      setStep("microphone");
    } catch (e: unknown) {
      setError(formatTauriError(e));
    } finally {
      setBusy(false);
    }
  };

  const saveMicrophone = async () => {
    if (busy) return;
    setBusy(true);
    try {
      setError("");
      if (micDevice) await update("mic_device", micDevice);
      setStep("data_directory");
    } catch (e: unknown) {
      setError(formatTauriError(e));
    } finally {
      setBusy(false);
    }
  };

  const handleEngineChange = (nextEngine: SttEngine) => {
    setSttEngine(nextEngine);
    const provider = getSttProvider(nextEngine);
    if (provider && !provider.isOffline) {
      setSttModel(provider.defaultModel);
    }
    if (
      aiFormat === "cloud" &&
      nextEngine !== "groq" &&
      nextEngine !== "openai"
    ) {
      setAiFormat("off");
    }
  };

  const saveStt = async () => {
    if (busy) return;
    setBusy(true);
    try {
      setError("");
      await update("stt_engine", sttEngine);
      await update("stt_language", sttLanguage);

      if (sttEngine === "whisper_cpp") {
        const trimmedBinary = binary.trim();
        const trimmedModel = model.trim();
        if (trimmedBinary || trimmedModel) {
          await updateWhisperPaths(trimmedBinary || null, trimmedModel || null);
        }
        await update("whisper_cpp_threads", threads);
      } else {
        const provider = getSttProvider(sttEngine);
        const trimmedKey = (apiKeys[sttEngine] ?? "").trim();
        if (provider?.apiKeySetting && trimmedKey) {
          await update(provider.apiKeySetting, trimmedKey);
        }
        if (provider?.requiresBaseUrl) {
          await update("custom_stt_base_url", customBaseUrl.trim());
        }
        const effectiveModel = sttModel.trim() || provider?.defaultModel || "";
        if (effectiveModel) {
          await update("stt_model", effectiveModel);
        }
      }

      if (
        aiFormat === "cloud" &&
        (sttEngine === "groq" || sttEngine === "openai")
      ) {
        const preset = getLlmPreset(sttEngine);
        if (preset) {
          await update("llm_engine", "openai_compatible");
          await update("llm_provider", preset.id);
          await update("llm_base_url", preset.baseUrl);
          await update("llm_reuse_stt_key", true);
          await update("llm_model", preset.defaultModel);
        }
      } else if (aiFormat === "rule_based") {
        await update("llm_engine", "rule_based");
      } else if (aiFormat === "off") {
        await update("llm_engine", "off");
      }

      setStep("hotkey");
    } catch (e: unknown) {
      setError(formatTauriError(e));
    } finally {
      setBusy(false);
    }
  };

  const saveHotkey = async () => {
    if (busy) return;
    setBusy(true);
    try {
      setHotkeyError("");
      await setHotkey(hotkeyKey, hotkeyMode);
      await loadSettings();
      setStep("smoke_test");
    } catch (e: unknown) {
      setHotkeyError(formatTauriError(e));
    } finally {
      setBusy(false);
    }
  };

  if (step === "welcome") {
    return (
      <WelcomeStep
        step={step}
        currentStepIdx={currentStepIdx}
        t={t}
        error={error}
        busy={busy}
        lang={language}
        theme={theme}
        soundCues={soundCues}
        onLanguageChange={(value) =>
          void persistQuickSetting("language", value, language, setLanguage)
        }
        onThemeChange={(next) =>
          void persistQuickSetting("theme", next, theme, setTheme)
        }
        onSoundCuesChange={(next) =>
          void persistQuickSetting("sound_cues", next, soundCues, setSoundCues)
        }
        onStart={() => void saveWelcomePreferences()}
        onSkip={() => void finish()}
      />
    );
  }
  if (step === "microphone") {
    return (
      <MicrophoneStep
        step={step}
        currentStepIdx={currentStepIdx}
        t={t}
        error={error}
        busy={busy}
        selectedDevice={micDevice}
        onDeviceChange={setMicDevice}
        onBack={() => goTo("welcome")}
        onContinue={() => void saveMicrophone()}
        onSkip={() => goTo("data_directory")}
      />
    );
  }
  if (step === "data_directory") {
    return (
      <DataDirectoryStep
        step={step}
        currentStepIdx={currentStepIdx}
        t={t}
        onBack={() => goTo("microphone")}
        onSkip={() => goTo("stt_setup")}
        onContinue={() => goTo("stt_setup")}
      />
    );
  }
  if (step === "stt_setup") {
    const activeProvider = getSttProvider(sttEngine);
    const activeApiKeySet = activeProvider?.apiKeySetting
      ? settings[`${activeProvider.apiKeySetting}_set`] === true
      : false;
    return (
      <SttSetupStep
        step={step}
        currentStepIdx={currentStepIdx}
        t={t}
        error={error}
        busy={busy}
        sttEngine={sttEngine}
        sttLanguage={sttLanguage}
        sttModel={sttModel}
        customBaseUrl={customBaseUrl}
        apiKey={apiKeys[sttEngine] ?? ""}
        apiKeySet={activeApiKeySet}
        aiFormat={aiFormat}
        whisperBinary={binary}
        whisperModel={model}
        whisperThreads={threads}
        platform={platform}
        onEngineChange={handleEngineChange}
        onLanguageChange={setSttLanguage}
        onModelIdChange={setSttModel}
        onCustomBaseUrlChange={setCustomBaseUrl}
        onApiKeyChange={(value) =>
          setApiKeys((prev) => ({ ...prev, [sttEngine]: value }))
        }
        onAiFormatChange={setAiFormat}
        onThreadsChange={setThreads}
        onBinaryChange={setBinary}
        onModelChange={setModel}
        onSave={() => void saveStt()}
        onBack={() => goTo("data_directory")}
        onSkip={() => goTo("hotkey")}
      />
    );
  }
  if (step === "hotkey") {
    return (
      <HotkeyStep
        step={step}
        currentStepIdx={currentStepIdx}
        t={t}
        error={hotkeyError}
        busy={busy}
        hotkeyKey={hotkeyKey}
        hotkeyMode={hotkeyMode}
        platform={platform}
        onKeyChange={setHotkeyKey}
        onModeChange={setHotkeyMode}
        onBack={() => goTo("stt_setup")}
        onContinue={() => void saveHotkey()}
      />
    );
  }
  if (step === "smoke_test") {
    return (
      <SmokeTestStep
        step={step}
        currentStepIdx={currentStepIdx}
        t={t}
        busy={busy}
        hotkeyDisplay={hotkeyDisplay}
        onBack={() => goTo("hotkey")}
        onContinue={() => goTo("complete")}
        onSkip={() => goTo("complete")}
      />
    );
  }
  return (
    <CompleteStep
      step={step}
      currentStepIdx={currentStepIdx}
      t={t}
      error={error}
      busy={busy}
      hotkeyDisplay={hotkeyDisplay}
      hotkeyMode={hotkeyMode}
      micDevice={micDevice}
      sttEngine={sttEngine}
      sttLanguage={sttLanguage}
      llmEngine={setting(settings.llm_engine, "off")}
      llmProvider={setting(settings.llm_provider, "")}
      llmModel={setting(settings.llm_model, "")}
      onBack={() => goTo("smoke_test")}
      onFinish={() => void finish()}
    />
  );
}

function isStep(value: string): value is Step {
  return STEPS.some((step) => step === value);
}

function initialStep(value: unknown): Step {
  if (value === "quick_settings") return "welcome";
  return typeof value === "string" && isStep(value) ? value : "welcome";
}

function initialSttEngine(value: unknown): SttEngine {
  if (typeof value === "string") {
    const matched = getSttProvider(value);
    if (matched) return matched.id;
  }
  return "groq";
}

function initialAiFormat(
  settings: Settings,
  sttEngine: SttEngine,
): AiFormatChoice {
  if (settings.llm_engine === "rule_based") return "rule_based";
  if (
    settings.llm_engine === "openai_compatible" &&
    settings.llm_reuse_stt_key === true &&
    (settings.llm_provider === "groq" || settings.llm_provider === "openai") &&
    settings.llm_provider === sttEngine
  ) {
    return "cloud";
  }
  return "off";
}

function setting(value: unknown, fallback: string) {
  return typeof value === "string" ? value : fallback;
}

function boolSetting(value: unknown, fallback: boolean) {
  return typeof value === "boolean" ? value : fallback;
}

function numberSetting(value: unknown, fallback: number) {
  return typeof value === "number" && Number.isFinite(value)
    ? value
    : fallback;
}
