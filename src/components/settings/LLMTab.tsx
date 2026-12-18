import { useCallback, useEffect, useRef, useState } from "react";
import { Check, Loader2, XCircle } from "lucide-react";

import { useDebouncedApiKey } from "../../hooks/useDebouncedApiKey";
import { invokeAction } from "../../lib/invokeAction";
import { useT } from "../../lib/i18n";
import { getBooleanSetting, getStringSetting } from "../../lib/settingsGuards";
import {
  errorCode,
  formatTauriError,
  testGroqApi,
  testOllama,
} from "../../lib/tauri";
import { useSettingsStore } from "../../stores/settingsStore";
import { Button } from "../ui/Button";
import { Input } from "../ui/Input";
import { Select } from "../ui/Select";
import { StatusBadge } from "../ui/StatusBadge";
import { toast } from "../ui/Toast";
import { SettingsGroup, SettingsHeader, SettingsRow } from "./SettingsLayout";

const DEFAULT_OLLAMA_MODEL = "qwen2.5:3b";
const DEFAULT_GROQ_MODEL = "llama-3.1-8b-instant";
const MODEL_SAVE_DEBOUNCE_MS = 600;

type TestStatus = "idle" | "testing" | "ok" | "fail" | "err";

interface OllamaTestState {
  status: "idle" | "testing" | "ok" | "err";
  model?: string;
  error?: string;
}

function defaultModelForEngine(engine: string): string | null {
  if (engine === "groq") return DEFAULT_GROQ_MODEL;
  if (engine === "ollama") return DEFAULT_OLLAMA_MODEL;
  return null;
}

function useDebouncedModel(
  storedModel: string,
  engine: string,
  update: (key: string, value: unknown) => Promise<void>,
) {
  const [localModel, setLocalModel] = useState(storedModel);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const pendingRef = useRef<string | null>(null);
  const updateRef = useRef(update);
  updateRef.current = update;

  useEffect(() => {
    setLocalModel(storedModel);
  }, [storedModel, engine]);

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
    const trimmed = pendingRef.current?.trim() ?? "";
    pendingRef.current = null;
    if (trimmed) {
      void invokeAction(() => updateRef.current("llm_model", trimmed));
    }
  }, []);

  useEffect(() => flush, [flush]);

  const onModelChange = useCallback((value: string) => {
    setLocalModel(value);
    if (timerRef.current) {
      clearTimeout(timerRef.current);
      timerRef.current = null;
    }
    const trimmed = value.trim();
    if (!trimmed) {
      pendingRef.current = null;
      return;
    }
    pendingRef.current = value;
    timerRef.current = setTimeout(() => {
      timerRef.current = null;
      pendingRef.current = null;
      void invokeAction(() => updateRef.current("llm_model", trimmed));
    }, MODEL_SAVE_DEBOUNCE_MS);
  }, []);

  return { localModel, setLocalModel, onModelChange, flush, cancel };
}

export function LLMTab() {
  const t = useT();
  const settings = useSettingsStore((s) => s.settings);
  const update = useSettingsStore((s) => s.update);
  const engine = getStringSetting(settings.llm_engine, "ollama");
  const storedModel = getStringSetting(
    settings.llm_model,
    defaultModelForEngine(engine) ?? DEFAULT_OLLAMA_MODEL,
  );
  const groqKeySet = getBooleanSetting(settings.groq_api_key_set, false);
  const [testStatus, setTestStatus] = useState<TestStatus>("idle");
  const [ollamaTest, setOllamaTest] = useState<OllamaTestState>({
    status: "idle",
  });
  const testTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    return () => {
      if (testTimerRef.current) clearTimeout(testTimerRef.current);
    };
  }, []);

  const {
    localModel,
    setLocalModel,
    onModelChange,
    flush: flushModelSave,
    cancel: cancelModelSave,
  } = useDebouncedModel(storedModel, engine, update);

  const { localKey, onKeyChange } = useDebouncedApiKey(
    getStringSetting(settings.groq_api_key, ""),
    update,
    t("settings.stt.saved"),
  );

  const handleEngineChange = (nextEngine: string) => {
    cancelModelSave();
    setOllamaTest({ status: "idle" });
    const nextModel = defaultModelForEngine(nextEngine);
    if (nextModel) setLocalModel(nextModel);
    void invokeAction(async () => {
      await update("llm_engine", nextEngine);
      if (nextModel) await update("llm_model", nextModel);
    });
  };

  const handleTestApi = async () => {
    if (!localKey.trim() && !groqKeySet) return;
    if (testTimerRef.current) {
      clearTimeout(testTimerRef.current);
      testTimerRef.current = null;
    }
    setTestStatus("testing");
    try {
      await testGroqApi(localKey.trim() || null);
      setTestStatus("ok");
      toast(t("settings.llm.connected"));
    } catch (e: unknown) {
      const code = errorCode(e);
      if (code === "LlmApiKeyInvalid" || code === "SttApiKeyInvalid") {
        setTestStatus("fail");
        toast(t("settings.llm.invalid_key"), "error");
      } else {
        setTestStatus("err");
        toast(formatTauriError(e), "error");
      }
    } finally {
      testTimerRef.current = setTimeout(() => {
        setTestStatus("idle");
        testTimerRef.current = null;
      }, 3000);
    }
  };

  const handleTestOllama = async () => {
    const trimmed = localModel.trim();
    if (!trimmed) return;
    setOllamaTest({ status: "testing" });
    try {
      await testOllama(trimmed);
      setOllamaTest({ status: "ok", model: trimmed });
      toast(t("settings.llm.ollama_ready", { model: trimmed }));
    } catch (e: unknown) {
      const msg = formatTauriError(e);
      setOllamaTest({ status: "err", error: msg });
      toast(msg, "error");
    }
  };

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
              { value: "ollama", label: "Ollama (Local)" },
              { value: "groq", label: "Groq Llama 3.1 (Cloud)" },
              { value: "rule_based", label: "Rule-based (No LLM)" },
              { value: "off", label: "Off" },
            ]}
            value={engine}
            onChange={(e) => handleEngineChange(e.target.value)}
            className="w-full sm:w-52"
          />
        </SettingsRow>
      </SettingsGroup>

      {engine === "ollama" && (
        <SettingsGroup title={t("settings.llm.ollama_group")}>
          <div className="flex flex-col gap-3 px-4 py-4">
            <Input
              label={t("settings.llm.ollama_model")}
              placeholder={DEFAULT_OLLAMA_MODEL}
              value={localModel}
              onChange={(e) => {
                setOllamaTest({ status: "idle" });
                onModelChange(e.target.value);
              }}
              onBlur={flushModelSave}
            />
            <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
              <span className="text-xs text-vx-text-dim">
                {t("settings.llm.ollama_hint")}
              </span>
              <div className="flex items-center gap-2.5">
                {ollamaTest.status === "testing" && (
                  <StatusBadge tone="ember">
                    <Loader2 className="h-3 w-3 animate-spin" />
                    {t("settings.llm.testing")}
                  </StatusBadge>
                )}
                {ollamaTest.status === "ok" && ollamaTest.model && (
                  <StatusBadge tone="success">
                    <Check className="h-3 w-3" />
                    {t("settings.llm.ollama_ready", {
                      model: ollamaTest.model,
                    })}
                  </StatusBadge>
                )}
                {ollamaTest.status === "err" && ollamaTest.error && (
                  <StatusBadge tone="error">
                    <XCircle className="h-3 w-3" />
                    {ollamaTest.error}
                  </StatusBadge>
                )}
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={() => void handleTestOllama()}
                  disabled={
                    ollamaTest.status === "testing" || !localModel.trim()
                  }
                >
                  {t("settings.llm.test_ollama")}
                </Button>
              </div>
            </div>
          </div>
        </SettingsGroup>
      )}

      {engine === "groq" && (
        <SettingsGroup title={t("settings.llm.groq_group")}>
          <div className="flex flex-col gap-3 px-4 py-4">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="text-xs font-medium text-vx-text-secondary">
                {t("settings.llm.api_key")}
              </span>
              <StatusBadge tone="neutral">
                {t("settings.stt.shared_with_llm")}
              </StatusBadge>
            </div>
            <Input
              aria-label={t("settings.llm.api_key")}
              type="password"
              showPasswordToggle
              placeholder={
                groqKeySet ? t("settings.llm.saved_placeholder") : "gsk_..."
              }
              value={localKey}
              onChange={(e) => onKeyChange(e.target.value)}
            />
            <Input
              label={t("settings.llm.groq_model")}
              placeholder={DEFAULT_GROQ_MODEL}
              hint={t("settings.llm.groq_model_hint")}
              value={localModel}
              onChange={(e) => onModelChange(e.target.value)}
              onBlur={flushModelSave}
            />
            <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
              <span className="text-xs text-vx-text-dim">
                {t("settings.llm.api_key_hint")}
              </span>
              <div className="flex items-center gap-2.5">
                <GroqStatusBadge status={testStatus} t={t} />
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={() => void handleTestApi()}
                  disabled={
                    testStatus === "testing" ||
                    (!localKey.trim() && !groqKeySet)
                  }
                >
                  {t("settings.llm.test_conn")}
                </Button>
              </div>
            </div>
          </div>
        </SettingsGroup>
      )}
    </div>
  );
}

function GroqStatusBadge({
  status,
  t,
}: {
  status: TestStatus;
  t: (key: string) => string;
}) {
  if (status === "idle") return null;
  if (status === "testing") {
    return (
      <StatusBadge tone="ember">
        <Loader2 className="h-3 w-3 animate-spin" />
        {t("settings.llm.testing")}
      </StatusBadge>
    );
  }
  if (status === "ok") {
    return (
      <StatusBadge tone="success">
        <Check className="h-3 w-3" />
        {t("settings.llm.connected")}
      </StatusBadge>
    );
  }
  return (
    <StatusBadge tone={status === "fail" ? "error" : "warning"}>
      <XCircle className="h-3 w-3" />
      {status === "fail"
        ? t("settings.llm.invalid_key")
        : t("settings.llm.conn_fail")}
    </StatusBadge>
  );
}
