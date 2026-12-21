// Curated icon identifiers and 5 starter templates for Custom Formatting Modes.

export const CUSTOM_MODE_PREFIX = "custom:";

export const CUSTOM_MODE_ICONS = [
  "sparkles",
  "file-text",
  "list",
  "code",
  "mail",
  "languages",
  "message-square",
  "briefcase",
] as const;

export type CustomModeIconId = (typeof CUSTOM_MODE_ICONS)[number];

export interface ModeTemplate {
  id: string;
  nameKey: string;
  descriptionKey: string;
  icon: CustomModeIconId;
  prompt: string;
  sampleText: string;
}

export function formatCustomModeId(id: string): string {
  return `${CUSTOM_MODE_PREFIX}${id}`;
}

export function parseCustomModeId(mode: string): string | null {
  if (!mode.startsWith(CUSTOM_MODE_PREFIX)) {
    return null;
  }
  const suffix = mode.slice(CUSTOM_MODE_PREFIX.length);
  return suffix.length > 0 ? suffix : null;
}

export const MODE_TEMPLATES: readonly ModeTemplate[] = [
  {
    id: "meeting_notes",
    nameKey: "settings.modes.template.meeting_notes.name",
    descriptionKey: "settings.modes.template.meeting_notes.desc",
    icon: "file-text",
    prompt:
      "Format the transcript into concise meeting notes with three sections: Summary, Decisions, and Action Items (include owner names when mentioned). Preserve exact names, dates, and numbers.",
    sampleText:
      "so yeah we decided to ship v0.10 next Tuesday and Budi will finalize the release checklist while Sarah updates the docs before Friday",
  },
  {
    id: "bullet_summary",
    nameKey: "settings.modes.template.bullet_summary.name",
    descriptionKey: "settings.modes.template.bullet_summary.desc",
    icon: "list",
    prompt:
      "Summarize the transcript into clear, concise bullet points capturing only the key ideas and facts. Remove filler words and repetition without inventing details.",
    sampleText:
      "um basically we tested the new audio pipeline today and cold start dropped by forty percent, memory usage stayed under two hundred megabytes, and Linux X11 passed all smoke tests",
  },
  {
    id: "coding_prompt",
    nameKey: "settings.modes.template.coding_prompt.name",
    descriptionKey: "settings.modes.template.coding_prompt.desc",
    icon: "code",
    prompt:
      "Rewrite spoken instructions into a structured engineering prompt with Goal, Requirements, and Acceptance Criteria. Preserve technical identifiers, file names, and constraints verbatim.",
    sampleText:
      "please add a retry button to the history panel error state, make sure it calls reload on click, keep the existing secondary button style, and don't change the loading skeleton",
  },
  {
    id: "formal_email",
    nameKey: "settings.modes.template.formal_email.name",
    descriptionKey: "settings.modes.template.formal_email.desc",
    icon: "mail",
    prompt:
      "Rewrite the transcript as a polite, clear, and professional email body with a natural greeting and concise paragraphs. Preserve all commitments, dates, and names.",
    sampleText:
      "hey Rina thanks for sending over the Q3 numbers, I reviewed them and everything looks solid except section four where the forecast needs an update by Wednesday morning",
  },
  {
    id: "natural_translation",
    nameKey: "settings.modes.template.natural_translation.name",
    descriptionKey: "settings.modes.template.natural_translation.desc",
    icon: "languages",
    prompt:
      "Clean up filler words and translate the transcript into natural, idiomatic English (or Indonesian if the input is already in English). Keep tone and technical terms accurate.",
    sampleText:
      "jadi menurut aku fitur mode kustom ini bakal ngebantu banget buat tim yang sering bikin catatan rapat setiap pagi",
  },
];
