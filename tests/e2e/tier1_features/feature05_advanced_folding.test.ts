import { describe, expect, test } from "bun:test";
import {
  createPromptEditorState,
  toggleAdvancedSettings,
  updatePromptEditorParameters,
} from "../harness/contractAdapters";

describe("Tier 1 - Feature 05: Advanced Parameters Folding", () => {
  test("Feature 5.1: advanced settings toggle defaults to folded (false)", () => {
    const editor = createPromptEditorState();
    expect(editor.showAdvanced).toBe(false);
  });

  test("Feature 5.2: expanding advanced settings reveals advanced LLM parameters", () => {
    const editor = createPromptEditorState();
    const expanded = toggleAdvancedSettings(editor);
    expect(expanded.showAdvanced).toBe(true);
    expect(expanded.temperature).toBeDefined();
    expect(expanded.top_p).toBeDefined();
  });

  test("Feature 5.3: temperature default is within standard inference bounds [0, 2]", () => {
    const editor = createPromptEditorState();
    expect(editor.temperature).toBeGreaterThanOrEqual(0);
    expect(editor.temperature).toBeLessThanOrEqual(2);
  });

  test("Feature 5.4: top_p default adheres to probability bounds [0, 1]", () => {
    const editor = createPromptEditorState();
    expect(editor.top_p).toBeGreaterThanOrEqual(0);
    expect(editor.top_p).toBeLessThanOrEqual(1);
  });

  test("Feature 5.5: folding does not reset or lose modified parameter draft values", () => {
    const editor = createPromptEditorState();
    // Expand and modify values
    const expanded = toggleAdvancedSettings(editor);
    const updated = updatePromptEditorParameters(expanded, {
      temperature: 0.2,
      top_p: 0.95,
      max_tokens: 2048,
    });
    expect(updated.success).toBe(true);

    // Fold back
    const folded = toggleAdvancedSettings(updated.state);
    expect(folded.showAdvanced).toBe(false);

    // Verify values remain intact
    expect(folded.temperature).toBe(0.2);
    expect(folded.top_p).toBe(0.95);
    expect(folded.max_tokens).toBe(2048);
  });

  test("Feature 5.6: prevents edits when prompt is marked locked", () => {
    const lockedEditor = createPromptEditorState({ locked: true });
    const result = updatePromptEditorParameters(lockedEditor, {
      temperature: 1.5,
    });
    expect(result.success).toBe(false);
    expect(result.state.temperature).toBe(0.7);
  });
});
