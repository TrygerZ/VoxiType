import type { SttEngineId } from "../../types/app";

export type Step =
  | "welcome"
  | "microphone"
  | "data_directory"
  | "stt_setup"
  | "hotkey"
  | "smoke_test"
  | "complete";

export type SttEngine = SttEngineId;
export type AiFormatChoice = "off" | "cloud" | "rule_based" | "later";
export type TestStatus = "idle" | "testing" | "ok" | "fail" | "err";
export type TFunc = (key: string, vars?: Record<string, string | number>) => string;

export const STEPS: Step[] = [
  "welcome",
  "microphone",
  "data_directory",
  "stt_setup",
  "hotkey",
  "smoke_test",
  "complete",
];

export const STEP_LABELS: Record<Step, string> = {
  welcome: "onboarding.steps.label.intro",
  microphone: "onboarding.steps.label.microphone",
  data_directory: "onboarding.steps.label.data_directory",
  stt_setup: "onboarding.steps.label.stt",
  hotkey: "onboarding.steps.label.hotkey",
  smoke_test: "onboarding.steps.label.smoke_test",
  complete: "onboarding.steps.label.complete",
};

export const SETUP_STEPS: Step[] = [
  "microphone",
  "data_directory",
  "stt_setup",
  "hotkey",
  "smoke_test",
];
