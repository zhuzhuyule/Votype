import { useEffect, useMemo, useRef, useState } from "react";
import {
  CornerDownLeft,
  Eye,
  GraduationCap,
  Mic,
  Search,
  Sparkles,
  SunMoon,
} from "lucide-react";
import { NAV_ITEMS, type NavSection } from "./Sidebar";
import type { AppSettings, CapsuleThemeId, WorkbenchMode } from "../types";

interface CommandItem {
  id: string;
  group: "导航跳转" | "快捷操作" | "胶囊材质";
  title: string;
  subtitle?: string;
  keywords: string;
  shortcut?: string;
  icon: typeof Search;
  run: () => void;
}

interface Props {
  open: boolean;
  settings: AppSettings;
  onClose: () => void;
  onNavigate: (section: NavSection) => void;
  onToggleDictation: () => void;
  onToggleMode: (mode: WorkbenchMode) => void;
  onPatchSettings: (patch: Partial<AppSettings>) => void;
  onTriggerAssistant: () => void;
}

export function CommandPalette({
  open,
  settings,
  onClose,
  onNavigate,
  onToggleDictation,
  onToggleMode,
  onPatchSettings,
  onTriggerAssistant,
}: Props) {
  const [query, setQuery] = useState("");
  const [selectedIndex, setSelectedIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  const items = useMemo<CommandItem[]>(() => {
    const navCmds: CommandItem[] = NAV_ITEMS.map((item) => ({
      id: `nav-${item.id}`,
      group: "导航跳转",
      title: item.label,
      subtitle: item.proOnly && settings.workbenchMode !== "pro" ? "将自动开启专业模式" : undefined,
      keywords: `${item.label} ${item.id} ${item.shortcutKey}`,
      shortcut: `⌘${item.shortcutKey}`,
      icon: item.icon,
      run: () => {
        if (item.proOnly && settings.workbenchMode !== "pro") {
          onToggleMode("pro");
        }
        onNavigate(item.id);
      },
    }));

    const actionCmds: CommandItem[] = [
      {
        id: "act-dictate",
        group: "快捷操作",
        title: "开始 / 停止试录听写",
        subtitle: "直接呼出原生悬浮胶囊进行语音听写",
        keywords: "试录 录音 听写 开始 停止 mic dictate",
        icon: Mic,
        run: onToggleDictation,
      },
      {
        id: "act-polish",
        group: "快捷操作",
        title: settings.polishEnabled ? "关闭文本智能润色" : "开启文本智能润色",
        subtitle: settings.polishEnabled ? "当前已开启后处理润色" : "当前为原文直出模式",
        keywords: "润色 后处理 polish llm",
        icon: Sparkles,
        run: () => onPatchSettings({ polishEnabled: !settings.polishEnabled }),
      },
      {
        id: "act-assistant",
        group: "快捷操作",
        title: "呼出看屏助手问答",
        subtitle: "静默识别当前屏幕内容并结合语音提问",
        keywords: "看屏 助手 识屏 ocr assistant",
        icon: Eye,
        run: onTriggerAssistant,
      },
      {
        id: "act-mode",
        group: "快捷操作",
        title: settings.workbenchMode === "pro" ? "切换回简易模式" : "切换到专业模式",
        subtitle: "展开或收敛提示词、分应用规则与词库扩展",
        keywords: "专业 简易 模式 pro simple mode",
        icon: GraduationCap,
        run: () =>
          onToggleMode(settings.workbenchMode === "pro" ? "simple" : "pro"),
      },
      {
        id: "act-theme",
        group: "快捷操作",
        title: settings.theme === "dark" ? "切换为浅色明皮主题" : "切换为深色暗皮主题",
        subtitle: "调整主工作台外观主题",
        keywords: "浅色 深色 主题 明皮 暗黑 theme light dark",
        icon: SunMoon,
        run: () =>
          onPatchSettings({ theme: settings.theme === "dark" ? "light" : "dark" }),
      },
    ];

    const capsuleMaterials: Array<{ id: CapsuleThemeId; label: string; desc: string }> = [
      { id: "light", label: "悬浮胶囊：浅色毛玻璃", desc: "柔和冰白磨砂，浅色桌面自然融入" },
      { id: "outline", label: "悬浮胶囊：纯白描边", desc: "纯白底面配精细蓝灰描边，清晰锐利" },
      { id: "dark", label: "悬浮胶囊：深邃石板", desc: "石板暗玻璃质感，高对比度显示" },
    ];

    const capsuleCmds: CommandItem[] = capsuleMaterials.map((m) => ({
      id: `capsule-${m.id}`,
      group: "胶囊材质",
      title: m.label,
      subtitle: settings.capsuleTheme === m.id ? `${m.desc}（当前）` : m.desc,
      keywords: `胶囊 悬浮窗 材质 风格 ${m.label} ${m.id}`,
      icon: Sparkles,
      run: () => onPatchSettings({ capsuleTheme: m.id }),
    }));

    return [...navCmds, ...actionCmds, ...capsuleCmds];
  }, [
    onNavigate,
    onPatchSettings,
    onToggleDictation,
    onToggleMode,
    onTriggerAssistant,
    settings.capsuleTheme,
    settings.polishEnabled,
    settings.theme,
    settings.workbenchMode,
  ]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return items;
    return items.filter(
      (item) =>
        item.title.toLowerCase().includes(q) ||
        (item.subtitle?.toLowerCase().includes(q) ?? false) ||
        item.keywords.toLowerCase().includes(q)
    );
  }, [items, query]);

  useEffect(() => {
    if (!open) return;
    setQuery("");
    setSelectedIndex(0);
    const id = window.requestAnimationFrame(() => inputRef.current?.focus());
    return () => window.cancelAnimationFrame(id);
  }, [open]);

  useEffect(() => {
    setSelectedIndex(0);
  }, [query]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
        return;
      }
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setSelectedIndex((prev) =>
          filtered.length === 0 ? 0 : (prev + 1) % filtered.length
        );
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        setSelectedIndex((prev) =>
          filtered.length === 0
            ? 0
            : (prev - 1 + filtered.length) % filtered.length
        );
        return;
      }
      if (e.key === "Enter" && filtered[selectedIndex]) {
        e.preventDefault();
        const picked = filtered[selectedIndex];
        onClose();
        picked.run();
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [filtered, onClose, open, selectedIndex]);

  if (!open) return null;

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="快速命令面板"
      onClick={onClose}
      className="animate-backdrop-fade fixed inset-0 z-50 flex items-start justify-center bg-slate-900/18 px-4 pt-[12vh] backdrop-blur-[4px]"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="animate-modal-enter votype-glass-modal flex max-h-[68vh] w-full max-w-[540px] flex-col overflow-hidden rounded-[16px] border border-white/70"
      >
        <div className="flex items-center gap-2.5 border-b border-black/[0.06] px-4 py-3">
          <Search className="h-4 w-4 shrink-0 text-slate-400" strokeWidth={2} />
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="搜索页面、功能或快捷操作…"
            className="w-full bg-transparent text-[13.5px] text-slate-900 placeholder:text-slate-400 focus:outline-none focus-visible:shadow-none"
          />
          <kbd className="votype-kbd-sm shrink-0 text-slate-400">Esc</kbd>
        </div>

        <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain p-1.5">
          {filtered.length === 0 ? (
            <div className="py-10 text-center text-[12.5px] text-slate-400">
              未找到匹配的页面或命令
            </div>
          ) : (
            filtered.map((item, idx) => {
              const Icon = item.icon;
              const active = idx === selectedIndex;
              const prevGroup = idx > 0 ? filtered[idx - 1].group : null;
              return (
                <div key={item.id}>
                  {item.group !== prevGroup && (
                    <div className="px-2.5 pt-2 pb-1 text-[10.5px] font-semibold tracking-[0.03em] text-slate-400">
                      {item.group}
                    </div>
                  )}
                  <button
                    type="button"
                    onMouseEnter={() => setSelectedIndex(idx)}
                    onClick={() => {
                      onClose();
                      item.run();
                    }}
                    className={`flex w-full cursor-pointer items-center justify-between gap-3 rounded-[9px] px-2.5 py-2 text-left transition-colors ${
                      active
                        ? "bg-[#235DE2]/10 text-[#1B4BC0]"
                        : "text-slate-700 hover:bg-black/[0.04]"
                    }`}
                  >
                    <div className="flex min-w-0 items-center gap-2.5">
                      <span
                        className={`flex h-7 w-7 shrink-0 items-center justify-center rounded-[7px] ${
                          active
                            ? "bg-white text-[#235DE2] shadow-[0_1px_2px_rgba(35,93,226,0.16)]"
                            : "bg-slate-100/90 text-slate-500"
                        }`}
                      >
                        <Icon className="h-3.5 w-3.5" strokeWidth={1.9} />
                      </span>
                      <div className="min-w-0">
                        <div className="truncate text-[13px] font-medium">
                          {item.title}
                        </div>
                        {item.subtitle && (
                          <div className="truncate text-[11px] text-slate-400">
                            {item.subtitle}
                          </div>
                        )}
                      </div>
                    </div>

                    {item.shortcut ? (
                      <kbd className="votype-kbd-sm shrink-0">{item.shortcut}</kbd>
                    ) : active ? (
                      <CornerDownLeft className="h-3.5 w-3.5 shrink-0 text-[#235DE2]" />
                    ) : null}
                  </button>
                </div>
              );
            })
          )}
        </div>

        <div className="flex items-center justify-between border-t border-black/[0.05] bg-slate-50/60 px-3.5 py-2 text-[11px] text-slate-400">
          <div className="flex items-center gap-3">
            <span className="inline-flex items-center gap-1">
              <kbd className="votype-kbd-sm">↑</kbd>
              <kbd className="votype-kbd-sm">↓</kbd>
              选择
            </span>
            <span className="inline-flex items-center gap-1">
              <kbd className="votype-kbd-sm">↵</kbd>
              执行
            </span>
          </div>
          <span>随时按 ⌘K 呼出</span>
        </div>
      </div>
    </div>
  );
}
