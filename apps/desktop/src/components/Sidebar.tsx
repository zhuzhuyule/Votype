import { useEffect, useMemo, useState } from "react";
import { desktopApi } from "../api";
import {
  AppWindow,
  BarChart3,
  BookOpen,
  CalendarDays,
  Cpu,
  GraduationCap,
  Keyboard,
  LayoutDashboard,
  Search,
  Server,
  Settings,
  Sparkles,
} from "lucide-react";
import { tr } from "../i18n";
import type { HistoryEntry, WorkbenchMode } from "../types";
import { ToggleSwitch } from "./ui/Primitives";
import { VotypeLogo } from "./ui/VotypeLogo";

export type NavSection =
  | "dashboard"
  | "summary"
  | "shortcuts"
  | "models"
  | "general"
  | "prompts"
  | "appProfiles"
  | "vocabulary"
  | "system";

interface NavItemDef {
  id: NavSection;
  label: string;
  icon: typeof LayoutDashboard;
  shortcutKey: string;
  proOnly?: boolean;
}

export const NAV_ITEMS: NavItemDef[] = [
  { id: "dashboard", label: "仪表盘", icon: LayoutDashboard, shortcutKey: "1" },
  { id: "summary", label: "工作总结", icon: BarChart3, shortcutKey: "2" },
  { id: "shortcuts", label: "快捷键", icon: Keyboard, shortcutKey: "3" },
  { id: "models", label: "模型", icon: Cpu, shortcutKey: "4" },
  { id: "general", label: "通用设置", icon: Settings, shortcutKey: "5" },
  { id: "prompts", label: "提示词", icon: Sparkles, shortcutKey: "6", proOnly: true },
  { id: "appProfiles", label: "分应用规则", icon: AppWindow, shortcutKey: "7", proOnly: true },
  { id: "vocabulary", label: "词库与学习", icon: BookOpen, shortcutKey: "8", proOnly: true },
  { id: "system", label: "接口与系统", icon: Server, shortcutKey: "9", proOnly: true },
];

interface Props {
  active: NavSection;
  collapsed: boolean;
  mode: WorkbenchMode;
  uiLanguage?: string;
  history?: HistoryEntry[];
  selectedAppFilter?: string | null;
  selectedDateFilter?: string | null;
  onSelect: (section: NavSection) => void;
  onToggleMode: (mode: WorkbenchMode) => void;
  onOpenCommandPalette?: () => void;
  onQuickFilterApp?: (appName: string | null) => void;
  onQuickFilterDate?: (isoDate: string | null) => void;
}

const WEEKDAY_LABELS = ["日", "一", "二", "三", "四", "五", "六"];

function toLocalIsoDate(date: Date): string {
  const y = date.getFullYear();
  const m = String(date.getMonth() + 1).padStart(2, "0");
  const d = String(date.getDate()).padStart(2, "0");
  return `${y}-${m}-${d}`;
}

export function Sidebar({
  active,
  collapsed,
  mode,
  uiLanguage = "zh",
  history = [],
  selectedAppFilter = null,
  selectedDateFilter = null,
  onSelect,
  onToggleMode,
  onOpenCommandPalette,
  onQuickFilterApp,
  onQuickFilterDate,
}: Props) {
  const isPro = mode === "pro";
  const coreItems = NAV_ITEMS.filter((item) => !item.proOnly);
  const proItems = NAV_ITEMS.filter((item) => item.proOnly);

  // Top 5 source apps derived from real history for 1-click timeline filtering
  const topApps = useMemo(() => {
    const counts = new Map<string, number>();
    for (const h of history) {
      const name = h.appName?.trim();
      if (!name) continue;
      counts.set(name, (counts.get(name) ?? 0) + 1);
    }
    return [...counts.entries()]
      .sort((a, b) => b[1] - a[1])
      .slice(0, 5);
  }, [history]);

  const topAppKey = topApps.map(([name]) => name).join("\u0000");
  const [appIcons, setAppIcons] = useState<Record<string, string>>({});

  useEffect(() => {
    if (!topAppKey) return;
    const names = topAppKey.split("\u0000").filter(Boolean);
    let cancelled = false;
    void desktopApi.getAppIcons(names).then((icons) => {
      if (!cancelled && icons && Object.keys(icons).length > 0) {
        setAppIcons((prev) => ({ ...prev, ...icons }));
      }
    });
    return () => {
      cancelled = true;
    };
  }, [topAppKey]);

  // Mini 7-day sparkline bar series
  const weekSeries = useMemo(() => {
    const today = new Date();
    today.setHours(0, 0, 0, 0);
    const countsByDay = new Map<string, number>();
    for (const h of history) {
      const iso = toLocalIsoDate(new Date(h.timestamp * 1000));
      countsByDay.set(iso, (countsByDay.get(iso) ?? 0) + 1);
    }
    const bars = Array.from({ length: 7 }, (_, i) => {
      const d = new Date(today);
      d.setDate(today.getDate() - (6 - i));
      const iso = toLocalIsoDate(d);
      return {
        iso,
        label: i === 6 ? "今" : WEEKDAY_LABELS[d.getDay()],
        count: countsByDay.get(iso) ?? 0,
        isToday: i === 6,
      };
    });
    const max = Math.max(1, ...bars.map((b) => b.count));
    const total = bars.reduce((sum, b) => sum + b.count, 0);
    return { bars, max, total };
  }, [history]);

  const renderNavItem = (item: NavItemDef) => {
    const Icon = item.icon;
    const isActive = active === item.id;
    return (
      <button
        key={item.id}
        type="button"
        onClick={() => onSelect(item.id)}
        title={collapsed ? `${item.label} (⌘${item.shortcutKey})` : undefined}
        aria-current={isActive ? "page" : undefined}
        className={`votype-press group relative flex w-full cursor-pointer items-center rounded-[9px] ${
          collapsed
            ? "mx-auto h-9 w-9 justify-center px-0"
            : "justify-between px-2.5 py-[7px]"
        } ${
          isActive
            ? "bg-white/95 text-slate-900 shadow-[0_1px_2.5px_rgba(24,39,75,0.08),0_0_0_1px_rgba(24,39,75,0.055),inset_0_1px_0_rgba(255,255,255,0.95)]"
            : "text-slate-600 hover:bg-black/[0.04] hover:text-slate-900"
        }`}
      >
        {isActive && !collapsed && (
          <span
            aria-hidden="true"
            className="absolute top-2 bottom-2 left-0.5 w-[2.5px] rounded-full bg-[#2563EB]"
          />
        )}
        <span className="flex min-w-0 items-center gap-2.5 pl-0.5">
          <Icon
            className={`h-[15.5px] w-[15.5px] shrink-0 transition-colors duration-150 ${
              isActive
                ? "text-[#2563EB]"
                : "text-slate-500 group-hover:text-slate-800"
            }`}
            strokeWidth={isActive ? 2.1 : 1.75}
          />
          {!collapsed && (
            <span
              className={`truncate text-[13px] ${
                isActive ? "font-semibold" : "font-medium"
              }`}
            >
              {tr(uiLanguage, item.label)}
            </span>
          )}
        </span>

        {!collapsed && (
          <span
            className={`flex h-[18px] min-w-[18px] shrink-0 items-center justify-center rounded-[5px] font-mono text-[10px] font-medium transition-colors duration-150 ${
              isActive
                ? "bg-[#2563EB]/10 text-[#2563EB]"
                : "text-slate-400/90 group-hover:text-slate-600"
            }`}
          >
            {item.shortcutKey}
          </span>
        )}
      </button>
    );
  };

  return (
    <aside
      aria-label="主导航"
      className={`votype-glass-sidebar flex h-full min-h-0 shrink-0 flex-col border-r border-[var(--border-hairline)] select-none transition-[width] duration-200 [transition-timing-function:cubic-bezier(0.23,1,0.32,1)] ${
        collapsed ? "w-[64px]" : "w-[222px]"
      }`}
    >
      {/* Crisp Cupertino Brand Header */}
      <div className="flex h-[50px] shrink-0 items-center justify-center px-3 pt-1.5">
        <div
          className={`flex w-full items-center gap-2.5 ${
            collapsed ? "justify-center" : "px-1.5"
          }`}
        >
          <VotypeLogo
            size={28}
            className="drop-shadow-[0_2px_4px_rgba(23,64,184,0.22)]"
          />
          {!collapsed && (
            <div className="min-w-0 flex-1 leading-tight">
              <div className="truncate text-[14px] font-semibold tracking-[-0.02em] text-slate-900">
                Votype
              </div>
              <div className="mt-0.5 text-[10.5px] font-medium text-slate-500">
                {isPro ? tr(uiLanguage, "专业模式") : tr(uiLanguage, "简易模式")}
              </div>
            </div>
          )}
        </div>
      </div>

      {/* Quick Command Trigger (Linear / Raycast ⌘K) */}
      {onOpenCommandPalette && (
        <div className="shrink-0 px-2.5 pt-1 pb-2">
          <button
            type="button"
            onClick={onOpenCommandPalette}
            title="快速命令面板 (⌘K)"
            aria-label="打开快速命令面板"
            className={`votype-press flex w-full cursor-pointer items-center rounded-[8px] border border-black/[0.06] bg-white/75 text-slate-500 shadow-[0_1px_1.5px_rgba(24,39,75,0.03),inset_0_1px_0_rgba(255,255,255,0.85)] hover:border-black/[0.12] hover:bg-white hover:text-slate-800 ${
              collapsed ? "mx-auto h-8 w-8 justify-center px-0" : "h-7 justify-between px-2.5"
            }`}
          >
            <span className="flex items-center gap-1.5 text-[11.5px]">
              <Search className="h-3.5 w-3.5 shrink-0 text-slate-400" strokeWidth={2} />
              {!collapsed && <span>快速跳转…</span>}
            </span>
            {!collapsed && <kbd className="votype-kbd-sm text-[9.5px] text-slate-400">⌘K</kbd>}
          </button>
        </div>
      )}

      {/* Grouped Navigation Items */}
      <nav className="votype-scroll-quiet min-h-0 flex-1 overflow-y-auto overscroll-contain px-2.5 pb-2.5">
        {!collapsed && (
          <div className="px-2.5 pb-1 text-[10.5px] font-semibold tracking-[0.03em] text-slate-400">
            工作台
          </div>
        )}
        <div className="space-y-0.5">{coreItems.map(renderNavItem)}</div>

        {isPro && (
          <>
            <div className="my-3 h-px bg-black/[0.05]" />
            {!collapsed && (
              <div className="px-2.5 pb-1 text-[10.5px] font-semibold tracking-[0.03em] text-slate-400">
                专业扩展
              </div>
            )}
            <div className="space-y-0.5">{proItems.map(renderNavItem)}</div>
          </>
        )}

        {/* Quick Source-App Filter (from Votype reference sidebar) */}
        {!collapsed && topApps.length > 0 && onQuickFilterApp && (
          <div className="mt-4 border-t border-black/[0.05] pt-3">
            <div className="mb-1 flex items-center justify-between px-2.5 text-[10.5px] font-semibold tracking-[0.03em] text-slate-400">
              <span>来源应用</span>
              {selectedAppFilter && (
                <button
                  type="button"
                  onClick={() => onQuickFilterApp(null)}
                  className="font-normal text-[#235DE2] hover:underline"
                >
                  清除
                </button>
              )}
            </div>
            <div className="space-y-0.5">
              {topApps.map(([appName, count]) => {
                const picked = active === "dashboard" && selectedAppFilter === appName;
                return (
                  <button
                    key={appName}
                    type="button"
                    onClick={() => {
                      onSelect("dashboard");
                      onQuickFilterApp(picked ? null : appName);
                    }}
                    className={`votype-press flex w-full items-center justify-between rounded-[8px] px-2.5 py-1.5 text-[12px] transition-colors ${
                      picked
                        ? "bg-white font-semibold text-[#235DE2] shadow-[0_1px_2px_rgba(35,53,80,0.08)]"
                        : "text-slate-600 hover:bg-black/[0.04] hover:text-slate-900"
                    }`}
                  >
                    <span className="flex min-w-0 items-center gap-2">
                      {appIcons[appName] ? (
                        <img
                          src={appIcons[appName]}
                          alt=""
                          aria-hidden="true"
                          className="h-[18px] w-[18px] shrink-0 rounded-[4px] object-contain"
                        />
                      ) : (
                        <span
                          className={`flex h-[18px] w-[18px] shrink-0 items-center justify-center rounded-[5px] text-[10px] font-semibold ${
                            picked
                              ? "bg-[#EEF4FF] text-[#235DE2]"
                              : "bg-slate-200/80 text-slate-600"
                          }`}
                        >
                          {appName.slice(0, 1).toUpperCase()}
                        </span>
                      )}
                      <span className="truncate">{appName}</span>
                    </span>
                    <span className="tabular-nums text-[10.5px] text-slate-400">
                      {count}
                    </span>
                  </button>
                );
              })}
            </div>
          </div>
        )}

        {/* Mini 7-Day Sparkline Bar Chart (click bar to filter day, title jumps to Summary) */}
        {!collapsed && onQuickFilterDate && (
          <div className="mt-4 border-t border-black/[0.05] px-2 pt-3">
            <button
              type="button"
              onClick={() => onSelect("summary")}
              className="flex w-full items-center gap-1.5 px-0.5 text-[11px] text-slate-500 transition-colors hover:text-[#235DE2]"
              title="查看完整工作总结"
            >
              <CalendarDays className="h-3 w-3 shrink-0" strokeWidth={1.9} />
              <span>近 7 日听写</span>
              <strong className="ml-auto font-semibold tabular-nums text-slate-700">
                {weekSeries.total} 条
              </strong>
            </button>
            <div className="mt-2 grid grid-cols-7 gap-1">
              {weekSeries.bars.map((bar) => {
                const picked = active === "dashboard" && selectedDateFilter === bar.iso;
                const heightPct = bar.count > 0 ? Math.max(18, Math.round((bar.count / weekSeries.max) * 100)) : 8;
                return (
                  <button
                    key={bar.iso}
                    type="button"
                    aria-pressed={picked}
                    title={`${bar.iso} · ${bar.count} 条`}
                    onClick={() => {
                      onSelect("dashboard");
                      onQuickFilterDate(picked ? null : bar.iso);
                    }}
                    className={`group flex flex-col items-center gap-1 rounded-md py-1 transition-colors ${
                      picked
                        ? "bg-[#EEF4FF] text-[#235DE2] ring-1 ring-[#235DE2]/60"
                        : bar.isToday
                          ? "font-semibold text-[#235DE2]"
                          : "text-slate-400 hover:bg-black/[0.03] hover:text-slate-700"
                    }`}
                  >
                    <span className="flex h-9 w-full items-end justify-center">
                      <span
                        className={`block w-[58%] rounded-[3px] transition-colors ${
                          picked || bar.isToday
                            ? "bg-[#235DE2]"
                            : bar.count > 0
                              ? "bg-[#AEC6FC] group-hover:bg-[#235DE2]"
                              : "bg-slate-200/90"
                        }`}
                        style={{ height: `${heightPct}%` }}
                      />
                    </span>
                    <span className="text-[10px] leading-none">{bar.label}</span>
                  </button>
                );
              })}
            </div>
          </div>
        )}
      </nav>

      {/* Bottom Pro / Expert Mode Switch */}
      <div className="border-t border-black/[0.06] px-3.5 py-3">
        <div
          className={`flex items-center ${
            collapsed ? "justify-center" : "justify-between"
          }`}
        >
          {!collapsed && (
            <div className="flex items-center gap-2 text-[12px] font-medium text-slate-600">
              <GraduationCap className="h-[15px] w-[15px] text-slate-500" strokeWidth={1.85} />
              <span>{tr(uiLanguage, "专业模式")}</span>
            </div>
          )}
          <ToggleSwitch
            checked={isPro}
            onChange={(checked) => onToggleMode(checked ? "pro" : "simple")}
            ariaLabel="切换专业模式"
          />
        </div>
      </div>
    </aside>
  );
}
