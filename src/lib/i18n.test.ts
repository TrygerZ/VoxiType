import { beforeEach, describe, expect, it, vi } from "vitest";

const { invokeMock } = vi.hoisted(() => ({
  invokeMock: vi.fn().mockResolvedValue([]),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));
vi.unmock("./tauri");

import { en, id } from "./i18n";
import { getHistory, searchHistory } from "./tauri";
import type { HistoryFilter } from "../types/app";
import type { LanguageChangedEvent } from "../types/events";

describe("i18n dictionary integrity and v0.8.1 keys", () => {
  it("keeps exact key parity between English and Indonesian dictionaries", () => {
    expect(Object.keys(en).sort()).toEqual(Object.keys(id).sort());
  });

  it("defines non-empty translations for all v0.8.1 UI keys in EN and ID", () => {
    const requiredKeys = [
      "widget.error",
      "onboarding.stt.groq.key_required",
      "file.show_result",
      "file.hide_result",
      "settings.llm.groq_model",
      "settings.llm.groq_model_hint",
      "settings.stt.binary_placeholder",
      "settings.stt.model_placeholder",
    ] as const;

    for (const key of requiredKeys) {
      expect(en[key], `en[${key}] missing`).toBeTruthy();
      expect(id[key], `id[${key}] missing`).toBeTruthy();
    }
  });

  it("does not tell users to type whisper-cli or rely on PATH in read-only picker hints", () => {
    const hintKeys = [
      "settings.stt.binary_hint",
      "onboarding.stt.offline.binary_hint_windows",
      "onboarding.stt.offline.binary_hint_mac",
      "onboarding.stt.offline.binary_hint_linux",
    ] as const;

    for (const key of hintKeys) {
      for (const [locale, dict] of [
        ["en", en],
        ["id", id],
      ] as const) {
        const text = dict[key] ?? "";
        expect(text, `${locale}[${key}] should exist`).toBeTruthy();
        expect(text, `${locale}[${key}] should not mention PATH`).not.toMatch(
          /\bPATH\b/i,
        );
        expect(
          text,
          `${locale}[${key}] should not instruct manual entry`,
        ).not.toMatch(/enter whisper-cli|isi whisper-cli/i);
      }
    }
  });
});

describe("v0.8.1 history IPC filter and event contracts", () => {
  beforeEach(() => {
    invokeMock.mockClear();
  });

  it("forwards HistoryFilter on getHistory and searchHistory", async () => {
    const filter: HistoryFilter = {
      mode: "email",
      source_lang: "id",
      pinned_only: true,
      limit: 50,
      offset: 10,
    };

    await getHistory(filter);
    expect(invokeMock).toHaveBeenCalledWith("get_history", { filter });

    await searchHistory("meeting", filter);
    expect(invokeMock).toHaveBeenCalledWith("search_history", {
      query: "meeting",
      filter,
    });
  });

  it("accepts typed LanguageChangedEvent payload shape", () => {
    const event: LanguageChangedEvent = { language: "id" };
    expect(event.language).toBe("id");
  });
});
