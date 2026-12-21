import { fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { CustomModeEditor } from "./CustomModeEditor";
import * as tauri from "../../lib/tauri";
import { useCustomModesStore } from "../../stores/customModesStore";
import { useSettingsStore } from "../../stores/settingsStore";
import type { CustomMode } from "../../types/app";

const CREATED_MODE: CustomMode = {
  id: "mode-1",
  name: "Meeting Notes",
  prompt: "Summarize into action items.",
  icon: "file-text",
  default_language: "en",
  sort_order: 0,
  created_at: "2026-01-01T00:00:00Z",
  updated_at: "2026-01-01T00:00:00Z",
};

describe("CustomModeEditor", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useCustomModesStore.getState().reset();
    useSettingsStore.setState({
      settings: {
        language: "en",
        stt_language: "id",
        llm_engine: "openai_compatible",
      },
      loaded: true,
      error: null,
    });
  });

  it("creates a new custom mode with selected icon and language", async () => {
    const user = userEvent.setup();
    vi.mocked(tauri.createCustomMode).mockResolvedValueOnce(CREATED_MODE);
    const onClose = vi.fn();
    const onSaved = vi.fn();

    render(
      <CustomModeEditor
        initial={{
          name: "",
          icon: "sparkles",
          default_language: null,
          prompt: "",
        }}
        onClose={onClose}
        onSaved={onSaved}
      />,
    );

    const nameInput = screen.getByLabelText("Name");
    expect(nameInput).toHaveFocus();
    await user.type(nameInput, "  Meeting Notes  ");

    const docIconBtn = screen.getByRole("button", { name: "Document" });
    await user.click(docIconBtn);
    expect(docIconBtn).toHaveAttribute("aria-pressed", "true");

    await user.selectOptions(
      screen.getByLabelText("Default language (optional)"),
      "en",
    );
    await user.type(
      screen.getByLabelText("Formatting instructions (Prompt)"),
      "  Summarize into action items.  ",
    );

    await user.click(screen.getByRole("button", { name: "Save Mode" }));

    expect(tauri.createCustomMode).toHaveBeenCalledWith({
      name: "Meeting Notes",
      icon: "file-text",
      default_language: "en",
      prompt: "Summarize into action items.",
    });
    expect(onSaved).toHaveBeenCalledWith(CREATED_MODE, false);
  });

  it("updates an existing custom mode and sends null for global language", async () => {
    const user = userEvent.setup();
    const updated: CustomMode = {
      ...CREATED_MODE,
      name: "Updated Notes",
      default_language: null,
    };
    vi.mocked(tauri.updateCustomMode).mockResolvedValueOnce(updated);
    const onSaved = vi.fn();

    render(
      <CustomModeEditor
        initial={{
          id: CREATED_MODE.id,
          name: CREATED_MODE.name,
          icon: CREATED_MODE.icon,
          default_language: CREATED_MODE.default_language,
          prompt: CREATED_MODE.prompt,
        }}
        onClose={vi.fn()}
        onSaved={onSaved}
      />,
    );

    expect(
      screen.getByRole("dialog", { name: "Edit Custom Mode" }),
    ).toBeInTheDocument();

    const nameInput = screen.getByLabelText("Name");
    await user.clear(nameInput);
    await user.type(nameInput, "Updated Notes");
    await user.selectOptions(
      screen.getByLabelText("Default language (optional)"),
      "",
    );
    await user.click(screen.getByRole("button", { name: "Save Mode" }));

    expect(tauri.updateCustomMode).toHaveBeenCalledWith("mode-1", {
      name: "Updated Notes",
      icon: "file-text",
      default_language: null,
      prompt: "Summarize into action items.",
    });
    expect(onSaved).toHaveBeenCalledWith(updated, true);
  });

  it("validates required and max-length constraints for name and prompt", async () => {
    const user = userEvent.setup();
    render(
      <CustomModeEditor
        initial={{ name: "", icon: "sparkles", prompt: "" }}
        onClose={vi.fn()}
        onSaved={vi.fn()}
      />,
    );

    await user.click(screen.getByRole("button", { name: "Save Mode" }));
    expect(screen.getByText("Mode name is required.")).toBeInTheDocument();
    expect(
      screen.getByText("Formatting prompt is required."),
    ).toBeInTheDocument();
    expect(tauri.createCustomMode).not.toHaveBeenCalled();

    const nameInput = screen.getByLabelText("Name");
    fireEvent.change(nameInput, { target: { value: "a".repeat(61) } });

    const promptInput = screen.getByLabelText("Formatting instructions (Prompt)");
    fireEvent.change(promptInput, { target: { value: "p".repeat(2001) } });

    await user.click(screen.getByRole("button", { name: "Save Mode" }));
    expect(
      screen.getByText("Mode name must be 60 characters or fewer."),
    ).toBeInTheDocument();
    expect(
      screen.getByText("Formatting prompt must be 2000 characters or fewer."),
    ).toBeInTheDocument();
    expect(tauri.createCustomMode).not.toHaveBeenCalled();
  });

  it("dismisses on Escape key press even after clicking non-focusable dialog text", async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    render(
      <CustomModeEditor
        initial={{ name: "", icon: "sparkles", prompt: "" }}
        onClose={onClose}
        onSaved={vi.fn()}
      />,
    );

    await user.click(screen.getByText("Create Custom Mode"));
    await user.keyboard("{Escape}");
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("runs Test Prompt and renders formatted preview on success", async () => {
    const user = userEvent.setup();
    vi.mocked(tauri.testCustomModePrompt).mockResolvedValueOnce(
      "- Ship v0.10 next Tuesday",
    );

    render(
      <CustomModeEditor
        initial={{
          name: "Notes",
          icon: "file-text",
          prompt: "Format as bullets.",
          sampleText: "so we ship v0.10 next Tuesday",
        }}
        onClose={vi.fn()}
        onSaved={vi.fn()}
      />,
    );

    await user.click(screen.getByRole("button", { name: "Test Prompt" }));

    expect(tauri.testCustomModePrompt).toHaveBeenCalledWith(
      "Format as bullets.",
      "so we ship v0.10 next Tuesday",
      "id",
    );
    const preview = await screen.findByRole("status");
    expect(preview).toHaveTextContent("- Ship v0.10 next Tuesday");
  });

  it.each(["off", "rule_based", ""])(
    "shows explicit LLM-off error without calling IPC when llm_engine is %j",
    async (llmEngine) => {
      const user = userEvent.setup();
      useSettingsStore.setState({
        settings: {
          language: "en",
          stt_language: "en",
          llm_engine: llmEngine,
        },
        loaded: true,
        error: null,
      });

      render(
        <CustomModeEditor
          initial={{
            name: "Notes",
            icon: "file-text",
            prompt: "Format as bullets.",
            sampleText: "hello world",
          }}
          onClose={vi.fn()}
          onSaved={vi.fn()}
        />,
      );

      await user.click(screen.getByRole("button", { name: "Test Prompt" }));

      expect(tauri.testCustomModePrompt).not.toHaveBeenCalled();
      expect(screen.getByRole("alert")).toHaveTextContent(
        "AI Formatting is currently Off. Enable an LLM in Settings -> AI Formatting to test prompts.",
      );
    },
  );

  it("shows inline error when Test Prompt IPC fails", async () => {
    const user = userEvent.setup();
    vi.mocked(tauri.testCustomModePrompt).mockRejectedValueOnce(
      new Error("API timeout"),
    );

    render(
      <CustomModeEditor
        initial={{
          name: "Notes",
          icon: "file-text",
          prompt: "Format as bullets.",
          sampleText: "sample",
        }}
        onClose={vi.fn()}
        onSaved={vi.fn()}
      />,
    );

    await user.click(screen.getByRole("button", { name: "Test Prompt" }));

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Prompt test failed: API timeout");
  });
});
