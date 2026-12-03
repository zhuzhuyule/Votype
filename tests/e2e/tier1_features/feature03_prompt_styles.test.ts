import { describe, expect, test } from "bun:test";
import { PROMPT_STYLE_PRESETS } from "../harness/fixtures";

describe("Tier 1 - Feature 03: Prompt Style Presets", () => {
  test("Feature 3.1: contains Concise, Natural, Formal, and Markdown style presets", () => {
    const presetIds = PROMPT_STYLE_PRESETS.map((p) => p.id);
    expect(presetIds).toContain("concise");
    expect(presetIds).toContain("natural");
    expect(presetIds).toContain("formal");
    expect(presetIds).toContain("markdown");
  });

  test("Feature 3.2: concise style directive targets brevity and removing filler speech words", () => {
    const concise = PROMPT_STYLE_PRESETS.find((p) => p.id === "concise");
    expect(concise).toBeDefined();
    expect(concise?.directive).toContain("精简");
    expect(concise?.directive).toMatch(/口语词|冗余|紧凑/);
  });

  test("Feature 3.3: natural style directive targets conversational polish and grammar fix", () => {
    const natural = PROMPT_STYLE_PRESETS.find((p) => p.id === "natural");
    expect(natural).toBeDefined();
    expect(natural?.directive).toContain("自然流畅");
    expect(natural?.directive).toMatch(/错别字|语病/);
  });

  test("Feature 3.4: formal style directive targets professional business/official tone", () => {
    const formal = PROMPT_STYLE_PRESETS.find((p) => p.id === "formal");
    expect(formal).toBeDefined();
    expect(formal?.directive).toContain("公文");
    expect(formal?.directive).toMatch(/得体|严谨|商务/);
  });

  test("Feature 3.5: markdown style directive requests structured markdown formatting", () => {
    const md = PROMPT_STYLE_PRESETS.find((p) => p.id === "markdown");
    expect(md).toBeDefined();
    expect(md?.directive).toContain("Markdown");
    expect(md?.directive).toMatch(/标题|列表|排版/);
  });

  test("Feature 3.6: style presets include dual-language labels (Chinese & English)", () => {
    for (const preset of PROMPT_STYLE_PRESETS) {
      expect(preset.nameZh.length).toBeGreaterThan(0);
      expect(preset.nameEn.length).toBeGreaterThan(0);
    }
  });
});
