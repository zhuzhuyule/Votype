import type { AppProfile, AppReviewPolicy } from "../../../lib/types";

/**
 * 单个应用程序规则预设定义
 */
export interface AppRulePreset {
  /** 预设唯一标识，例如 "code_vscode", "term_terminal" */
  id: string;
  /** 应用程序主标识名（对应 app_to_profile 的 Key 与系统识别名） */
  appName: string;
  /** 界面友好展示名称，例如 "VS Code", "Terminal" */
  displayName: string;
  /** 所属类别，匹配 app_category（CodeEditor | Terminal | InstantMessaging | Notes） */
  category: "CodeEditor" | "Terminal" | "InstantMessaging" | "Notes" | string;
  /** 预设审查/处理策略 */
  policy: AppReviewPolicy;
  /** 预设绑定的提示词 ID：为 null 时沿用默认润色，终端类设为 "__SKIP_POST_PROCESS__" */
  prompt_id: string | null;
  /** 常见跨平台/多语言别名（用于去重检测与多别名关联） */
  aliases?: string[];
  /** 预设图标名（可选） */
  icon?: string | null;
}

/**
 * 类别预设分组定义
 */
export interface CategoryPresetGroup {
  /** 类别名称 */
  category: string;
  /** 多语言文案键或默认展示文本 */
  labelKey: string;
  /** 该类别的默认处理策略 */
  defaultPolicy: AppReviewPolicy;
  /** 该类别的默认提示词 ID */
  defaultPromptId: string | null;
  /** 该类别包含的具体应用预设列表 */
  presets: AppRulePreset[];
}

export interface GeneratePresetsResult {
  profiles: AppProfile[];
  appToProfile: Record<string, string>;
  addedCount: number;
  skippedCount: number;
}

export const APP_CATEGORY_PRESETS: CategoryPresetGroup[] = [
  {
    category: "CodeEditor",
    labelKey: "settings.postProcess.rules.categories.codeEditor",
    defaultPolicy: "always",
    defaultPromptId: null,
    presets: [
      {
        id: "code_vscode",
        appName: "Visual Studio Code",
        displayName: "VS Code",
        category: "CodeEditor",
        policy: "always",
        prompt_id: null,
        aliases: ["Code", "VS Code", "VSCodium"],
      },
      {
        id: "code_cursor",
        appName: "Cursor",
        displayName: "Cursor",
        category: "CodeEditor",
        policy: "always",
        prompt_id: null,
      },
      {
        id: "code_xcode",
        appName: "Xcode",
        displayName: "Xcode",
        category: "CodeEditor",
        policy: "always",
        prompt_id: null,
      },
      {
        id: "code_intellij",
        appName: "IntelliJ IDEA",
        displayName: "IntelliJ IDEA",
        category: "CodeEditor",
        policy: "always",
        prompt_id: null,
        aliases: ["IntelliJ IDEA Ultimate", "IntelliJ IDEA Community", "idea"],
      },
      {
        id: "code_sublime",
        appName: "Sublime Text",
        displayName: "Sublime Text",
        category: "CodeEditor",
        policy: "always",
        prompt_id: null,
        aliases: ["sublime_text"],
      },
      {
        id: "code_pycharm",
        appName: "PyCharm",
        displayName: "PyCharm",
        category: "CodeEditor",
        policy: "always",
        prompt_id: null,
        aliases: ["PyCharm Professional", "PyCharm Community"],
      },
      {
        id: "code_webstorm",
        appName: "WebStorm",
        displayName: "WebStorm",
        category: "CodeEditor",
        policy: "always",
        prompt_id: null,
      },
      {
        id: "code_android_studio",
        appName: "Android Studio",
        displayName: "Android Studio",
        category: "CodeEditor",
        policy: "always",
        prompt_id: null,
        aliases: ["studio"],
      },
    ],
  },
  {
    category: "Terminal",
    labelKey: "settings.postProcess.rules.categories.terminal",
    defaultPolicy: "never",
    defaultPromptId: "__SKIP_POST_PROCESS__",
    presets: [
      {
        id: "term_terminal",
        appName: "Terminal",
        displayName: "Terminal",
        category: "Terminal",
        policy: "never",
        prompt_id: "__SKIP_POST_PROCESS__",
        aliases: ["Apple Terminal"],
      },
      {
        id: "term_iterm2",
        appName: "iTerm2",
        displayName: "iTerm2",
        category: "Terminal",
        policy: "never",
        prompt_id: "__SKIP_POST_PROCESS__",
        aliases: ["iTerm"],
      },
      {
        id: "term_warp",
        appName: "Warp",
        displayName: "Warp",
        category: "Terminal",
        policy: "never",
        prompt_id: "__SKIP_POST_PROCESS__",
        aliases: ["WarpTerminal"],
      },
      {
        id: "term_alacritty",
        appName: "Alacritty",
        displayName: "Alacritty",
        category: "Terminal",
        policy: "never",
        prompt_id: "__SKIP_POST_PROCESS__",
      },
      {
        id: "term_ghostty",
        appName: "Ghostty",
        displayName: "Ghostty",
        category: "Terminal",
        policy: "never",
        prompt_id: "__SKIP_POST_PROCESS__",
      },
      {
        id: "term_kitty",
        appName: "kitty",
        displayName: "Kitty",
        category: "Terminal",
        policy: "never",
        prompt_id: "__SKIP_POST_PROCESS__",
        aliases: ["Kitty"],
      },
    ],
  },
  {
    category: "InstantMessaging",
    labelKey: "settings.postProcess.rules.categories.instantMessaging",
    defaultPolicy: "always",
    defaultPromptId: null,
    presets: [
      {
        id: "im_wechat",
        appName: "WeChat",
        displayName: "WeChat / 微信", // i18n-ignore
        category: "InstantMessaging",
        policy: "always",
        prompt_id: null,
        aliases: ["微信"], // i18n-ignore
      },
      {
        id: "im_lark",
        appName: "Lark",
        displayName: "飞书 / Lark", // i18n-ignore
        category: "InstantMessaging",
        policy: "always",
        prompt_id: null,
        aliases: ["飞书", "Feishu"], // i18n-ignore
      },
      {
        id: "im_dingtalk",
        appName: "DingTalk",
        displayName: "钉钉 / DingTalk", // i18n-ignore
        category: "InstantMessaging",
        policy: "always",
        prompt_id: null,
        aliases: ["钉钉"], // i18n-ignore
      },
      {
        id: "im_slack",
        appName: "Slack",
        displayName: "Slack",
        category: "InstantMessaging",
        policy: "always",
        prompt_id: null,
      },
      {
        id: "im_telegram",
        appName: "Telegram",
        displayName: "Telegram",
        category: "InstantMessaging",
        policy: "always",
        prompt_id: null,
        aliases: ["Telegram Desktop"],
      },
      {
        id: "im_teams",
        appName: "Microsoft Teams",
        displayName: "Microsoft Teams",
        category: "InstantMessaging",
        policy: "always",
        prompt_id: null,
        aliases: ["Teams"],
      },
      {
        id: "im_discord",
        appName: "Discord",
        displayName: "Discord",
        category: "InstantMessaging",
        policy: "always",
        prompt_id: null,
      },
    ],
  },
  {
    category: "Notes",
    labelKey: "settings.postProcess.rules.categories.notes",
    defaultPolicy: "always",
    defaultPromptId: null,
    presets: [
      {
        id: "notes_notion",
        appName: "Notion",
        displayName: "Notion",
        category: "Notes",
        policy: "always",
        prompt_id: null,
      },
      {
        id: "notes_obsidian",
        appName: "Obsidian",
        displayName: "Obsidian",
        category: "Notes",
        policy: "always",
        prompt_id: null,
      },
      {
        id: "notes_apple_notes",
        appName: "Notes",
        displayName: "Apple Notes / 备忘录", // i18n-ignore
        category: "Notes",
        policy: "always",
        prompt_id: null,
        aliases: ["备忘录", "Apple Notes"], // i18n-ignore
      },
      {
        id: "notes_logseq",
        appName: "Logseq",
        displayName: "Logseq",
        category: "Notes",
        policy: "always",
        prompt_id: null,
      },
      {
        id: "notes_craft",
        appName: "Craft",
        displayName: "Craft",
        category: "Notes",
        policy: "always",
        prompt_id: null,
      },
    ],
  },
];

/**
 * 获取所有内置预设应用列表
 */
export function getAllPresets(): AppRulePreset[] {
  return APP_CATEGORY_PRESETS.flatMap((group) => group.presets);
}

/**
 * 根据类别名称筛选预设列表（大小写无关）
 */
export function getPresetsForCategory(category: string): AppRulePreset[] {
  const targetCategory = category.trim().toLowerCase();
  const foundGroup = APP_CATEGORY_PRESETS.find(
    (group) => group.category.toLowerCase() === targetCategory,
  );
  return foundGroup ? [...foundGroup.presets] : [];
}

/**
 * 根据预设 ID 或类别批量生成规则配置，采用安全无破坏（Non-destructive Upsert）策略：
 * 绝不修改、覆盖或重置用户现存的配置规则与标题定制。
 */
export function generateProfilesFromPresets(
  presetIds: string[],
  existingProfiles: AppProfile[],
  existingAppToProfile: Record<string, string>,
): GeneratePresetsResult {
  const allPresets = getAllPresets();
  const selectedPresets: AppRulePreset[] = [];

  const lowerPresetIds = presetIds.map((id) => id.trim().toLowerCase());
  const selectAll = lowerPresetIds.includes("all");

  for (const preset of allPresets) {
    if (
      selectAll ||
      lowerPresetIds.includes(preset.id.toLowerCase()) ||
      lowerPresetIds.includes(preset.category.toLowerCase())
    ) {
      if (!selectedPresets.some((p) => p.id === preset.id)) {
        selectedPresets.push(preset);
      }
    }
  }

  const profiles: AppProfile[] = existingProfiles.map((p) => ({ ...p }));
  const appToProfile: Record<string, string> = { ...existingAppToProfile };

  let addedCount = 0;
  let skippedCount = 0;

  for (const preset of selectedPresets) {
    // 检查是否已有同名或匹配别名的映射
    const candidateNames = [preset.appName, ...(preset.aliases ?? [])];
    const isAppConfigured = Object.keys(appToProfile).some((mappedKey) =>
      candidateNames.some(
        (cand) => cand.toLowerCase() === mappedKey.toLowerCase(),
      ),
    );

    // 检查是否有同名 profile
    const isProfileConfigured = profiles.some(
      (p) =>
        p.id === preset.id ||
        candidateNames.some(
          (cand) => cand.toLowerCase() === p.name.toLowerCase(),
        ),
    );

    if (isAppConfigured || isProfileConfigured) {
      skippedCount++;
      continue;
    }

    // 增量添加新 Profile
    const newProfileId = `profile_${preset.id}_${Date.now()}_${Math.random().toString(36).substring(2, 7)}`;
    const newProfile: AppProfile = {
      id: newProfileId,
      name: preset.appName,
      policy: preset.policy,
      prompt_id: preset.prompt_id,
      icon: preset.icon ?? null,
      translate_to_english_on_insert: false,
      disable_selection_clipboard_fallback: false,
      rules: [],
    };

    profiles.push(newProfile);
    appToProfile[preset.appName] = newProfileId;

    if (preset.aliases) {
      for (const alias of preset.aliases) {
        const aliasLower = alias.toLowerCase();
        const conflict = Object.keys(appToProfile).some(
          (k) => k.toLowerCase() === aliasLower,
        );
        if (!conflict) {
          appToProfile[alias] = newProfileId;
        }
      }
    }

    addedCount++;
  }

  return {
    profiles,
    appToProfile,
    addedCount,
    skippedCount,
  };
}
