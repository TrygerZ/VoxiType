import { useEffect, useState } from "react";
import { ArrowLeft, Check, ChevronRight, Loader2, Mic, Square } from "lucide-react";

import {
  formatTauriError,
  onEvent,
  startRecording,
  stopRecording,
} from "../../../lib/tauri";
import { useAppStore } from "../../../stores/appStore";
import type {
  TranscriptionCompleteEvent,
  TranscriptionErrorEvent,
} from "../../../types/events";
import { Waveform } from "../../floating-widget/Waveform";
import { Button } from "../../ui/Button";
import { StatusBadge } from "../../ui/StatusBadge";
import { StepShell } from "../shared/StepShell";
import type { Step, TFunc } from "../types";

interface Props {
  step: Step;
  currentStepIdx: number;
  t: TFunc;
  busy: boolean;
  hotkeyDisplay: string;
  onBack: () => void;
  onContinue: () => void;
  onSkip: () => void;
}

export function SmokeTestStep({
  step,
  currentStepIdx,
  t,
  busy,
  hotkeyDisplay,
  onBack,
  onContinue,
  onSkip,
}: Props) {
  const [text, setText] = useState("");
  const [error, setError] = useState("");
  const [timedOut, setTimedOut] = useState(false);
  const [manualBusy, setManualBusy] = useState(false);
  const appState = useAppStore((s) => s.state);

  const isRecording = appState === "recording";
  const isProcessing = appState === "processing";

  useEffect(() => {
    const listeners = [
      onEvent<TranscriptionCompleteEvent>("transcription_complete", (event) => {
        setText(event.text);
        setError("");
        setTimedOut(false);
      }),
      onEvent<TranscriptionErrorEvent>("transcription_error", (event) =>
        setError(event.message),
      ),
    ];
    const timeout = window.setTimeout(() => setTimedOut(true), 30_000);
    return () => {
      window.clearTimeout(timeout);
      // Unlisten independently: one rejected registration must not stop the
      // siblings that did register from being torn down (leak on unmount).
      listeners.forEach((p) => p.then((fn) => fn()).catch(() => {}));
    };
  }, []);

  const handleManualToggle = async () => {
    if (manualBusy || isProcessing) return;
    setManualBusy(true);
    try {
      if (isRecording) {
        await stopRecording();
      } else {
        setError("");
        setTimedOut(false);
        await startRecording();
      }
    } catch (err: unknown) {
      setError(formatTauriError(err));
    } finally {
      setManualBusy(false);
    }
  };

  const inlineError = error
    ? `${t("onboarding.smoke_test.error", { message: error })} ${t("onboarding.smoke_test.troubleshoot")}`
    : undefined;
  const wordCount = text.trim() ? text.trim().split(/\s+/).length : 0;

  return (
    <StepShell
      step={step}
      currentStepIdx={currentStepIdx}
      t={t}
      title={t("onboarding.smoke_test.title")}
      description={t("onboarding.smoke_test.body_v2", { key: hotkeyDisplay })}
      error={inlineError}
      actions={
        <>
          <Button variant="ghost" size="lg" onClick={onBack}>
            <ArrowLeft className="h-4 w-4" />
            {t("onboarding.back")}
          </Button>
          <Button variant="ghost" size="lg" onClick={onSkip}>
            {t("onboarding.skip")}
          </Button>
          <Button
            variant="primary"
            size="lg"
            disabled={!text || busy || isProcessing}
            onClick={onContinue}
          >
            {t("onboarding.smoke_test.continue")}
            <ChevronRight className="h-4 w-4" />
          </Button>
        </>
      }
    >
      <div className="flex w-full max-w-md flex-col gap-3.5 rounded-[12px] border border-vx-border-subtle bg-vx-bg-surface p-5 text-left">
        <div className="flex flex-wrap items-center justify-center gap-3">
          {isProcessing ? (
            <StatusBadge tone="ember">
              <Loader2
                className="h-3 w-3 animate-spin motion-reduce:animate-none"
                aria-hidden="true"
              />
              {t("processing")}
            </StatusBadge>
          ) : isRecording ? (
            <StatusBadge tone="ember">{t("recording")}</StatusBadge>
          ) : (
            <StatusBadge tone="neutral">
              {t("onboarding.smoke_test.listening", { key: hotkeyDisplay })}
            </StatusBadge>
          )}
          <div className="flex w-16 items-center">
            <Waveform
              active={isRecording}
              barClassName="bg-vx-accent-ember"
            />
          </div>
        </div>

        <div className="flex justify-center">
          <Button
            type="button"
            variant={isRecording ? "danger" : "ember"}
            size="md"
            disabled={busy || manualBusy || isProcessing}
            onClick={() => void handleManualToggle()}
            className="min-h-[40px] w-full sm:w-auto"
          >
            {isRecording ? (
              <>
                <Square className="h-3.5 w-3.5 fill-current" aria-hidden="true" />
                {t("onboarding.smoke_test.stop_btn")}
              </>
            ) : (
              <>
                <Mic className="h-4 w-4" aria-hidden="true" />
                {t("onboarding.smoke_test.record_btn")}
              </>
            )}
          </Button>
        </div>

        <div className="flex min-h-24 items-center justify-center rounded-[8px] border border-vx-border-subtle bg-vx-bg-subtle p-4 text-sm">
          {isProcessing ? (
            <div
              role="status"
              aria-live="polite"
              className="flex items-center justify-center gap-2 text-vx-text-secondary"
            >
              <Loader2
                className="h-4 w-4 animate-spin text-vx-accent-ember motion-reduce:animate-none"
                aria-hidden="true"
              />
              <span>{t("onboarding.smoke_test.processing")}</span>
            </div>
          ) : text ? (
            <p className="vx-panel-reveal w-full text-left leading-relaxed text-vx-text-primary">
              {text}
            </p>
          ) : (
            <span className="text-vx-text-muted">
              {t("onboarding.smoke_test.waiting")}
            </span>
          )}
        </div>

        {timedOut && !text && !error && !isRecording && !isProcessing && (
          <p className="text-center text-xs text-vx-text-secondary">
            {t("onboarding.smoke_test.timeout")}
          </p>
        )}

        {text && !isProcessing && (
          <p
            role="status"
            className="flex items-center justify-center gap-1.5 text-xs text-vx-semantic-success"
          >
            <Check className="h-3.5 w-3.5" aria-hidden="true" />
            <span>
              {t("onboarding.smoke_test.success")} ·{" "}
              {t("onboarding.smoke_test.words", { count: wordCount })}
            </span>
          </p>
        )}
      </div>
    </StepShell>
  );
}
