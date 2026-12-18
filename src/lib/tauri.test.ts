import { describe, expect, it, vi } from "vitest";

const { invokeMock, listenMock } = vi.hoisted(() => ({
  invokeMock: vi.fn().mockResolvedValue(undefined),
  listenMock: vi.fn().mockResolvedValue(() => undefined),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));
vi.mock("@tauri-apps/api/event", () => ({ listen: listenMock }));
// The global test setup mocks this module wholesale; unmock it so the real
// invoke wrappers under test are exercised.
vi.unmock("./tauri");

import {
  ackWidgetHide,
  ackWidgetReveal,
  deletePerAppMode,
  fetchLlmModels,
  getActiveApp,
  getPerAppModes,
  listRunningApps,
  setPerAppMode,
  testLlmProvider,
  testSttProvider,
  updateDictionaryWord,
} from "./tauri";

describe("widget acknowledgement wrappers", () => {
  it("invokes ack_widget_reveal with the payload id", async () => {
    await ackWidgetReveal(7);
    expect(invokeMock).toHaveBeenCalledWith("ack_widget_reveal", { id: 7 });
  });

  it("invokes ack_widget_hide with the payload id", async () => {
    await ackWidgetHide(3);
    expect(invokeMock).toHaveBeenCalledWith("ack_widget_hide", { id: 3 });
  });
});

describe("provider wrappers", () => {
  it("invokes test_stt_provider, test_llm_provider, and fetch_llm_models with normalized payloads", async () => {
    await testSttProvider({ provider: "elevenlabs", apiKey: "xi-1" });
    expect(invokeMock).toHaveBeenCalledWith("test_stt_provider", {
      provider: "elevenlabs",
      apiKey: "xi-1",
      baseUrl: null,
      model: null,
    });

    await testLlmProvider({
      engine: "openai_compatible",
      provider: "local_ollama",
      baseUrl: "http://localhost:11434/v1",
      model: "qwen2.5:3b",
      reuseSttKey: false,
    });
    expect(invokeMock).toHaveBeenCalledWith("test_llm_provider", {
      engine: "openai_compatible",
      provider: "local_ollama",
      apiKey: null,
      baseUrl: "http://localhost:11434/v1",
      model: "qwen2.5:3b",
      reuseSttKey: false,
    });

    await fetchLlmModels({
      engine: "anthropic",
      provider: "anthropic",
      apiKey: "sk-ant-1",
    });
    expect(invokeMock).toHaveBeenCalledWith("fetch_llm_models", {
      engine: "anthropic",
      provider: "anthropic",
      apiKey: "sk-ant-1",
      baseUrl: null,
      reuseSttKey: null,
    });
  });
});

describe("per-app wrappers", () => {
  it("invokes typed per-app commands with matching arguments", async () => {
    const mapping = {
      id: 0,
      app_process_name: "code",
      app_display_name: "VS Code",
      mode_id: "dictation",
    };

    await getPerAppModes();
    expect(invokeMock).toHaveBeenCalledWith("get_per_app_modes");

    await setPerAppMode(mapping);
    expect(invokeMock).toHaveBeenCalledWith("set_per_app_mode", { mapping });

    await deletePerAppMode(42);
    expect(invokeMock).toHaveBeenCalledWith("delete_per_app_mode", { id: 42 });

    await getActiveApp();
    expect(invokeMock).toHaveBeenCalledWith("get_active_app");

    await listRunningApps();
    expect(invokeMock).toHaveBeenCalledWith("list_running_apps");
  });
});

describe("updateDictionaryWord wrapper", () => {
  it("invokes update_dictionary_word with entry payload", async () => {
    const entry = {
      id: "d1",
      word: "VoxiType",
      pronunciation: null,
      category: "custom",
      replacement: "VoxiType",
      language: "en",
      usage_count: 0,
      is_active: true,
    };
    await updateDictionaryWord(entry);
    expect(invokeMock).toHaveBeenCalledWith("update_dictionary_word", { entry });
  });
});
