import { describe, expect, test } from "bun:test";
import {
  getAllPresets,
  getPresetsForCategory,
  generateProfilesFromPresets,
  APP_CATEGORY_PRESETS,
} from "../src/components/settings/post-processing/rulePresets";
import type { AppProfile } from "../src/lib/types";

describe("rulePresets", () => {
  describe("preset inventory & metadata", () => {
    test("getAllPresets returns exactly 26 presets with unique IDs", () => {
      const presets = getAllPresets();
      expect(presets.length).toBe(26);

      const idSet = new Set<string>();
      for (const preset of presets) {
        expect(idSet.has(preset.id)).toBe(false);
        idSet.add(preset.id);
        expect(preset.appName).toBeTruthy();
        expect(preset.displayName).toBeTruthy();
        expect(preset.category).toBeTruthy();
      }
    });

    test("APP_CATEGORY_PRESETS has 4 distinct categories", () => {
      expect(APP_CATEGORY_PRESETS.length).toBe(4);
      const categories = APP_CATEGORY_PRESETS.map((g) => g.category);
      expect(categories).toEqual([
        "CodeEditor",
        "Terminal",
        "InstantMessaging",
        "Notes",
      ]);
    });

    test("Terminal presets strictly enforce never policy and skip post process token", () => {
      const termPresets = getPresetsForCategory("Terminal");
      expect(termPresets.length).toBe(6);
      for (const preset of termPresets) {
        expect(preset.policy).toBe("never");
        expect(preset.prompt_id).toBe("__SKIP_POST_PROCESS__");
      }
    });

    test("CodeEditor presets enforce always policy", () => {
      const editorPresets = getPresetsForCategory("CodeEditor");
      expect(editorPresets.length).toBe(8);
      for (const preset of editorPresets) {
        expect(preset.policy).toBe("always");
      }
    });

    test("getPresetsForCategory is case-insensitive and returns empty for unknown categories", () => {
      expect(getPresetsForCategory("terminal").length).toBe(6);
      expect(getPresetsForCategory("CODEEDITOR").length).toBe(8);
      expect(getPresetsForCategory("NonExistentCategory")).toEqual([]);
    });
  });

  describe("generateProfilesFromPresets", () => {
    test("generates all profiles when starting from empty configuration", () => {
      const result = generateProfilesFromPresets(["CodeEditor"], [], {});
      expect(result.addedCount).toBe(8);
      expect(result.skippedCount).toBe(0);
      expect(result.profiles.length).toBe(8);
      expect(Object.keys(result.appToProfile).length).toBeGreaterThanOrEqual(8);

      const vscodeProfile = result.profiles.find(
        (p) => p.name === "Visual Studio Code",
      );
      expect(vscodeProfile).toBeDefined();
      if (!vscodeProfile) return;
      expect(result.appToProfile["Visual Studio Code"]).toBe(vscodeProfile.id);
      // Aliases mapped
      expect(result.appToProfile["Code"]).toBe(vscodeProfile.id);
      expect(result.appToProfile["VS Code"]).toBe(vscodeProfile.id);
    });

    test("generates specific preset by ID", () => {
      const result = generateProfilesFromPresets(["term_warp"], [], {});
      expect(result.addedCount).toBe(1);
      expect(result.skippedCount).toBe(0);
      expect(result.profiles[0].name).toBe("Warp");
      expect(result.profiles[0].policy).toBe("never");
      expect(result.profiles[0].prompt_id).toBe("__SKIP_POST_PROCESS__");
    });

    test("non-destructive upsert preserves existing custom policy and rules", () => {
      const existingCursorProfile: AppProfile = {
        id: "profile_custom_cursor",
        name: "Cursor",
        policy: "never", // customized by user from default "always"
        prompt_id: "custom_prompt_123",
        translate_to_english_on_insert: true,
        disable_selection_clipboard_fallback: true,
        rules: [
          {
            id: "rule_1",
            pattern: "debug*",
            match_type: "text",
            policy: "never",
          },
        ],
      };
      const existingAppToProfile: Record<string, string> = {
        Cursor: "profile_custom_cursor",
      };

      const result = generateProfilesFromPresets(
        ["CodeEditor"],
        [existingCursorProfile],
        existingAppToProfile,
      );

      // 7 other code editors added, Cursor skipped
      expect(result.addedCount).toBe(7);
      expect(result.skippedCount).toBe(1);

      // Verify Cursor was NOT modified or overwritten
      const preservedCursor = result.profiles.find(
        (p) => p.id === "profile_custom_cursor",
      );
      expect(preservedCursor).toBeDefined();
      if (!preservedCursor) return;
      expect(preservedCursor.policy).toBe("never");
      expect(preservedCursor.prompt_id).toBe("custom_prompt_123");
      expect(preservedCursor.translate_to_english_on_insert).toBe(true);
      expect(preservedCursor.rules?.length).toBe(1);
    });

    test("idempotent execution adds 0 on repeated runs", () => {
      const firstRun = generateProfilesFromPresets(["Terminal"], [], {});
      expect(firstRun.addedCount).toBe(6);

      const secondRun = generateProfilesFromPresets(
        ["Terminal"],
        firstRun.profiles,
        firstRun.appToProfile,
      );
      expect(secondRun.addedCount).toBe(0);
      expect(secondRun.skippedCount).toBe(6);
      expect(secondRun.profiles.length).toBe(6);
    });
  });
});
