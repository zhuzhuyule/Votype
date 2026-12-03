import { describe, expect, test } from "bun:test";
import { generateProfilesFromPresets } from "../harness/contractAdapters";

describe("Tier 1 - Feature 10: App Rules Classification Presets", () => {
  test("Feature 10.1: generates CodeEditor presets with always policy", () => {
    const { newProfiles } = generateProfilesFromPresets([], ["CodeEditor"]);
    const vsCode = newProfiles.find(
      (p) =>
        p.name === "Visual Studio Code" || p.app_name === "Visual Studio Code",
    );

    expect(vsCode).toBeDefined();
    expect(vsCode?.policy).toBe("always");
  });

  test("Feature 10.2: generates Terminal presets with never policy and __SKIP_POST_PROCESS__ prompt", () => {
    const { newProfiles } = generateProfilesFromPresets([], ["Terminal"]);
    const terminal = newProfiles.find(
      (p) => p.name === "Terminal" || p.app_name === "Terminal",
    );

    expect(terminal).toBeDefined();
    expect(terminal?.policy).toBe("never");
    expect(terminal?.prompt_id).toBe("__SKIP_POST_PROCESS__");
  });

  test("Feature 10.3: generates InstantMessaging presets for WeChat, Slack, Discord, Telegram", () => {
    const { newProfiles, appToProfile } = generateProfilesFromPresets(
      [],
      ["InstantMessaging"],
    );
    const names = newProfiles.map((p) => p.name || p.app_name);

    expect(names.some((n) => /WeChat|微信/i.test(n))).toBe(true);
    expect(names.some((n) => /Slack/i.test(n))).toBe(true);
    expect(names.some((n) => /Discord/i.test(n))).toBe(true);
    expect(names.some((n) => /Telegram/i.test(n))).toBe(true);
  });

  test("Feature 10.4: preserves existing user-defined rules and prevents duplication", () => {
    const existing: any[] = [
      {
        id: "custom-user-rule",
        name: "Visual Studio Code",
        policy: "sometimes",
        prompt_id: "my-prompt",
      },
    ];

    const { newProfiles, addedCount } = generateProfilesFromPresets(existing, [
      "CodeEditor",
    ]);

    // Existing rule is preserved
    const vsCode = newProfiles.find((p) => p.name === "Visual Studio Code");
    expect(vsCode?.id).toBe("custom-user-rule");
    expect(vsCode?.policy).toBe("sometimes");
    expect(
      newProfiles.filter((p) => p.name === "Visual Studio Code").length,
    ).toBe(1);
    expect(addedCount).toBeGreaterThan(0);
  });

  test("Feature 10.5: calculates and returns addedCount of newly added policies", () => {
    const { addedCount, newProfiles } = generateProfilesFromPresets([]);
    expect(addedCount).toBe(newProfiles.length);
    expect(addedCount).toBeGreaterThanOrEqual(10);
  });

  test("Feature 10.6: supports selective category generation (e.g. only Terminal)", () => {
    const { newProfiles } = generateProfilesFromPresets([], ["Terminal"]);
    const allTerminal = newProfiles.every((p) => p.policy === "never");
    expect(allTerminal).toBe(true);
    expect(newProfiles.length).toBeGreaterThanOrEqual(2);
  });
});
