/** Lightweight ZH / EN i18n dictionary. Default is Chinese ("zh"). */

export type UiLang = "zh" | "en";

const EN: Record<string, string> = {
  "仪表盘": "Dashboard",
  "工作总结": "Summaries",
  "快捷键": "Shortcuts",
  "模型": "Models",
  "通用设置": "General",
  "提示词": "Prompts",
  "词库与学习": "Vocabulary",
  "分应用规则": "App Rules",
  "接口与系统": "System & API",
  "专业模式": "Pro Mode",
  "简易模式": "Simple Mode",
  "导入音视频": "Import Audio",
  "开始听写": "Dictate",
  "停止听写": "Stop",
  "润色": "Polish",
};

export function tr(lang: string | undefined, zh: string): string {
  if (lang === "en") {
    return EN[zh] ?? zh;
  }
  return zh;
}
