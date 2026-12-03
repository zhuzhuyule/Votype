import { describe, expect, test } from "bun:test";
import { generateProfilesFromPresets } from "../harness/contractAdapters";

describe("Tier 2 - Boundary: Feature 10 App Rules Classification Presets", () => {
  test("Boundary 10.1: generating presets on empty state creates complete preset suite", () => {
    const { newProfiles, addedCount } = generateProfilesFromPresets([]);
    expect(addedCount).toBeGreaterThanOrEqual(10);
    expect(newProfiles.length).toBe(addedCount);
  });

  test("Boundary 10.2: running preset generation twice in succession adds 0 on second run", () => {
    const run1 = generateProfilesFromPresets([]);
    const run2 = generateProfilesFromPresets(run1.newProfiles);

    expect(run2.addedCount).toBe(0);
    expect(run2.newProfiles.length).toBe(run1.newProfiles.length);
  });

  test("Boundary 10.3: case-insensitive app name match prevents duplicate rule creation", () => {
    const existing = [
      {
        id: "case-test-id",
        name: "visual studio code", // Lowercase
        policy: "always",
        prompt_id: null,
      },
    ];

    const { newProfiles } = generateProfilesFromPresets(existing, [
      "CodeEditor",
    ]);
    const vscodeEntries = newProfiles.filter(
      (p) => (p.name || "").toLowerCase() === "visual studio code",
    );
    expect(vscodeEntries.length).toBe(1);
  });

  test("Boundary 10.4: multi-language alias resolution (WeChat vs 微信) avoids duplicate profiles", () => {
    const existing = [
      {
        id: "wechat-zh",
        name: "微信",
        policy: "always",
        prompt_id: null,
      },
    ];

    const { newProfiles } = generateProfilesFromPresets(existing, [
      "InstantMessaging",
    ]);
    const wechatEntries = newProfiles.filter((p) =>
      /wechat|微信/i.test(p.name || ""),
    );
    expect(wechatEntries.length).toBe(1);
  });

  test("Boundary 10.5: invalid or unknown category name returns 0 added profiles safely", () => {
    const { newProfiles, addedCount } = generateProfilesFromPresets(
      [],
      ["NonExistentCategory"],
    );
    expect(addedCount).toBe(0);
    expect(newProfiles.length).toBe(0);
  });

  test("Boundary 10.6: terminal presets strictly enforce __SKIP_POST_PROCESS__ across all terminal apps", () => {
    const { newProfiles } = generateProfilesFromPresets([], ["Terminal"]);
    for (const profile of newProfiles) {
      expect(profile.policy).toBe("never");
      expect(profile.prompt_id).toBe("__SKIP_POST_PROCESS__");
    }
  });
});
