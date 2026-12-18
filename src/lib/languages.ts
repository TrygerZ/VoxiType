// Canonical 30 ISO 639-1 speech languages matching Rust CATALOG_LANGUAGES.

export interface LanguageEntry {
  readonly code: string;
  readonly name: string;
  readonly nativeName: string;
}

export const LANGUAGES: readonly LanguageEntry[] = [
  { code: "id", name: "Indonesian", nativeName: "Bahasa Indonesia" },
  { code: "en", name: "English", nativeName: "English" },
  { code: "ms", name: "Malay", nativeName: "Bahasa Melayu" },
  { code: "zh", name: "Chinese", nativeName: "中文" },
  { code: "ja", name: "Japanese", nativeName: "日本語" },
  { code: "ko", name: "Korean", nativeName: "한국어" },
  { code: "es", name: "Spanish", nativeName: "Español" },
  { code: "fr", name: "French", nativeName: "Français" },
  { code: "de", name: "German", nativeName: "Deutsch" },
  { code: "pt", name: "Portuguese", nativeName: "Português" },
  { code: "it", name: "Italian", nativeName: "Italiano" },
  { code: "nl", name: "Dutch", nativeName: "Nederlands" },
  { code: "ru", name: "Russian", nativeName: "Русский" },
  { code: "ar", name: "Arabic", nativeName: "العربية" },
  { code: "hi", name: "Hindi", nativeName: "हिन्दी" },
  { code: "th", name: "Thai", nativeName: "ไทย" },
  { code: "vi", name: "Vietnamese", nativeName: "Tiếng Việt" },
  { code: "tl", name: "Tagalog", nativeName: "Tagalog" },
  { code: "tr", name: "Turkish", nativeName: "Türkçe" },
  { code: "pl", name: "Polish", nativeName: "Polski" },
  { code: "uk", name: "Ukrainian", nativeName: "Українська" },
  { code: "sv", name: "Swedish", nativeName: "Svenska" },
  { code: "da", name: "Danish", nativeName: "Dansk" },
  { code: "no", name: "Norwegian", nativeName: "Norsk" },
  { code: "fi", name: "Finnish", nativeName: "Suomi" },
  { code: "cs", name: "Czech", nativeName: "Čeština" },
  { code: "el", name: "Greek", nativeName: "Ελληνικά" },
  { code: "he", name: "Hebrew", nativeName: "עברית" },
  { code: "ro", name: "Romanian", nativeName: "Română" },
  { code: "hu", name: "Hungarian", nativeName: "Magyar" },
] as const;

const LANGUAGES_BY_CODE = new Map<string, LanguageEntry>(
  LANGUAGES.map((entry) => [entry.code, entry]),
);

export function findLanguage(code: string): LanguageEntry | undefined {
  return LANGUAGES_BY_CODE.get(code.trim().toLowerCase());
}

export function getLanguageLabel(code: string): string {
  const entry = findLanguage(code);
  if (!entry) return code.toUpperCase();
  if (entry.name === entry.nativeName) return entry.name;
  return `${entry.name} (${entry.nativeName})`;
}

export function filterLanguages(query: string): LanguageEntry[] {
  const normalized = query.trim().toLowerCase();
  if (!normalized) return [...LANGUAGES];
  return LANGUAGES.filter(
    (entry) =>
      entry.code.toLowerCase().includes(normalized) ||
      entry.name.toLowerCase().includes(normalized) ||
      entry.nativeName.toLowerCase().includes(normalized),
  );
}
