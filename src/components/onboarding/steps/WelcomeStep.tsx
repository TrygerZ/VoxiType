import { ChevronRight } from "lucide-react";

import type { ThemePreference } from "../../../types/app";
import { Button } from "../../ui/Button";
import { Select } from "../../ui/Select";
import { StatusBadge } from "../../ui/StatusBadge";
import { Switch } from "../../ui/Switch";
import { StepProgress } from "../shared/StepProgress";
import type { Step, TFunc } from "../types";

const THEME_OPTIONS: ReadonlyArray<{
  value: ThemePreference;
  labelKey: string;
}> = [
  { value: "dark", labelKey: "settings.general.theme_dark" },
  { value: "light", labelKey: "settings.general.theme_light" },
  { value: "system", labelKey: "settings.general.theme_system" },
];

interface Props {
  step: Step;
  currentStepIdx: number;
  t: TFunc;
  error: string;
  busy: boolean;
  lang: string;
  theme: ThemePreference;
  soundCues: boolean;
  onLanguageChange: (value: string) => void;
  onThemeChange: (value: ThemePreference) => void;
  onSoundCuesChange: (value: boolean) => void;
  onStart: () => void;
  onSkip: () => void;
}

export function WelcomeStep({
  step,
  currentStepIdx,
  t,
  error,
  busy,
  lang,
  theme,
  soundCues,
  onLanguageChange,
  onThemeChange,
  onSoundCuesChange,
  onStart,
  onSkip,
}: Props) {
  const features = [
    {
      num: "01",
      title: t("onboarding.feature.dictate.title"),
      body: t("onboarding.feature.dictate.body"),
    },
    {
      num: "02",
      title: t("onboarding.feature.offline.title"),
      body: t("onboarding.feature.offline.body"),
    },
    {
      num: "03",
      title: t("onboarding.welcome.feature_languages_title"),
      body: t("onboarding.welcome.feature_languages_body"),
    },
  ];

  return (
    <main className="vx-app-bg flex h-full flex-col overflow-y-auto px-4 py-4 sm:px-8 sm:py-6">
      <div className="mx-auto flex w-full max-w-2xl flex-1 flex-col justify-between gap-4">
        <StepProgress step={step} currentStepIdx={currentStepIdx} t={t} />
        <div className="vx-panel-reveal my-auto flex flex-col items-center gap-5 py-2">
          <header className="flex flex-col items-center gap-2.5 text-center">
            <div className="flex h-12 w-12 items-center justify-center overflow-hidden rounded-[12px] border border-vx-border-default bg-vx-bg-surface p-2">
              <img
                src="/logo.png"
                alt="VoxiType"
                className="h-full w-full object-contain"
              />
            </div>
            <div className="flex flex-col gap-1">
              <h1 className="text-balance text-xl sm:text-2xl font-semibold tracking-tight text-vx-text-primary">
                {t("onboarding.welcome.title")}
              </h1>
              <p className="max-w-md text-pretty text-sm leading-relaxed text-vx-text-secondary">
                {t("onboarding.welcome.body")}
              </p>
            </div>
          </header>

          <section
            aria-label={t("onboarding.welcome.prefs_title")}
            className="flex w-full flex-col gap-3.5 rounded-[12px] border border-vx-border-subtle bg-vx-bg-surface p-4 text-left"
          >
            <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2">
              <Select
                label={t("onboarding.ui_language")}
                options={[
                  { value: "en", label: "English" },
                  { value: "id", label: "Bahasa Indonesia" },
                ]}
                value={lang}
                onChange={(event) => onLanguageChange(event.target.value)}
              />

              <div className="flex flex-col gap-1.5">
                <span className="text-xs font-medium text-vx-text-secondary">
                  {t("onboarding.welcome.theme_label")}
                </span>
                <div
                  role="group"
                  aria-label={t("onboarding.welcome.theme_label")}
                  className="grid grid-cols-3 rounded-[8px] border border-vx-border-subtle bg-vx-bg-subtle p-1"
                >
                  {THEME_OPTIONS.map((opt) => {
                    const active = theme === opt.value;
                    return (
                      <button
                        key={opt.value}
                        type="button"
                        aria-pressed={active}
                        onClick={() => onThemeChange(opt.value)}
                        className={`min-h-[34px] rounded-[6px] px-2.5 py-1 text-xs font-medium transition-colors duration-150 focus:outline-none focus-visible:ring-2 focus-visible:ring-vx-accent-ember ${
                          active
                            ? "bg-vx-bg-elevated text-vx-text-primary"
                            : "text-vx-text-secondary hover:text-vx-text-primary"
                        }`}
                      >
                        {t(opt.labelKey)}
                      </button>
                    );
                  })}
                </div>
              </div>
            </div>

            <div className="flex items-center justify-between gap-4 border-t border-vx-border-subtle pt-3.5">
              <div className="min-w-0">
                <p className="text-sm font-medium text-vx-text-primary">
                  {t("onboarding.sound_cues")}
                </p>
                <p className="mt-0.5 text-xs text-vx-text-secondary">
                  {t("onboarding.welcome.sound_desc")}
                </p>
              </div>
              <Switch
                checked={soundCues}
                onChange={onSoundCuesChange}
                ariaLabel={t("onboarding.sound_cues")}
              />
            </div>
          </section>

          <div className="grid w-full grid-cols-1 gap-3 sm:grid-cols-3">
            {features.map(({ num, title, body }) => (
              <div
                key={num}
                className="flex flex-col gap-1.5 rounded-[12px] border border-vx-border-subtle bg-vx-bg-surface p-3.5 text-left"
              >
                <StatusBadge
                  tone="neutral"
                  className="w-fit font-mono text-[11px]"
                >
                  {num}
                </StatusBadge>
                <span className="text-sm font-medium text-vx-text-primary">
                  {title}
                </span>
                <span className="text-xs leading-relaxed text-vx-text-secondary">
                  {body}
                </span>
              </div>
            ))}
          </div>

          {error && (
            <p
              role="alert"
              className="w-full max-w-md rounded-[8px] border border-vx-semantic-error/30 bg-vx-semantic-error-soft px-3 py-2 text-center text-xs text-vx-semantic-error"
            >
              {error}
            </p>
          )}
        </div>

        <footer className="flex flex-wrap items-center justify-center gap-3 pb-1">
          <Button variant="ghost" size="lg" disabled={busy} onClick={onSkip}>
            {t("onboarding.welcome.skip")}
          </Button>
          <Button variant="primary" size="lg" disabled={busy} onClick={onStart}>
            {t("onboarding.welcome.start")}
            <ChevronRight className="h-4 w-4" />
          </Button>
        </footer>
      </div>
    </main>
  );
}
