import { useEffect, useMemo, useState } from "react";
import { ChevronDown, ChevronUp, Globe2 } from "lucide-react";
import type { KeyboardLayoutInfo, KeyboardLayoutOverride } from "../../types";
import { KeycapCombo, type KeycapPlatform } from "./Primitives";

interface KeyDef {
  /** Canonical physical key ID (e.g. `"q"`, `"left_option"`, `"right_option"`, `"kana"`). */
  id: string;
  /** Optional generic alias so generic `"option"` highlights both left & right physical keys. */
  genericId?: string;
  label: string;
  sub?: string;
  grow?: number;
  /** Visual hint when a key is hardware-firmware-only on the selected platform (e.g. Windows Fn). */
  firmwareOnly?: boolean;
}

export type ResolvedKeyboardVariant =
  | "mac_ansi"
  | "mac_iso"
  | "mac_jis"
  | "win_ansi"
  | "win_iso";

export function resolveKeyboardVariant(
  override: KeyboardLayoutOverride | string | undefined,
  info: KeyboardLayoutInfo | null
): {
  variant: ResolvedKeyboardVariant;
  platform: KeycapPlatform;
  formFactor: "ansi" | "iso" | "jis";
} {
  if (
    override === "mac_ansi" ||
    override === "mac_iso" ||
    override === "mac_jis" ||
    override === "win_ansi" ||
    override === "win_iso"
  ) {
    const platform: KeycapPlatform = override.startsWith("win") ? "windows" : "macos";
    const formFactor = override.endsWith("jis")
      ? "jis"
      : override.endsWith("iso")
        ? "iso"
        : "ansi";
    return { variant: override, platform, formFactor };
  }

  const platform: KeycapPlatform =
    info?.platform === "windows"
      ? "windows"
      : info?.platform === "linux"
        ? "linux"
        : "macos";
  const formFactor = info?.formFactor ?? "ansi";

  if (platform === "windows" || platform === "linux") {
    return {
      variant: formFactor === "iso" ? "win_iso" : "win_ansi",
      platform,
      formFactor: formFactor === "iso" ? "iso" : "ansi",
    };
  }
  const variant: ResolvedKeyboardVariant =
    formFactor === "jis"
      ? "mac_jis"
      : formFactor === "iso"
        ? "mac_iso"
        : "mac_ansi";
  return { variant, platform, formFactor };
}

function buildRows(
  variant: ResolvedKeyboardVariant,
  keyLabels: Record<string, string>
): KeyDef[][] {
  const isWin = variant.startsWith("win");
  const isIso = variant.endsWith("iso");
  const isJis = variant === "mac_jis";
  const lbl = (id: string, fallback: string) => keyLabels[id] ?? fallback;

  const rowFn: KeyDef[] = [
    { id: "esc", label: "esc", grow: 1.35 },
    ...Array.from({ length: 12 }, (_, i) => ({
      id: `f${i + 1}`,
      label: `F${i + 1}`,
    })),
    { id: "lock", label: isWin ? "del" : "⌽", grow: 1.1 },
  ];

  const rowNum: KeyDef[] = [
    { id: "`", label: lbl("`", isIso ? "§" : "`") },
    ..."1234567890".split("").map((k) => ({ id: k, label: lbl(k, k) })),
    { id: "-", label: lbl("-", "-") },
    { id: "=", label: lbl("=", isJis ? "^" : "=") },
    ...(isJis ? [{ id: "jis_yen", label: "¥" }] : []),
    { id: "backspace", label: "⌫", grow: isJis ? 1.15 : 1.55 },
  ];

  const rowQ: KeyDef[] = [
    { id: "tab", label: "tab", grow: 1.5 },
    ..."qwertyuiop".split("").map((k) => ({ id: k, label: lbl(k, k.toUpperCase()) })),
    { id: "[", label: lbl("[", isJis ? "@" : "[") },
    { id: "]", label: lbl("]", isJis ? "[" : "]") },
    ...(isIso || isJis
      ? []
      : [{ id: "\\", label: lbl("\\", "\\") }]),
  ];

  const rowA: KeyDef[] = [
    { id: "capslock", label: "caps", grow: 1.8 },
    ..."asdfghjkl".split("").map((k) => ({ id: k, label: lbl(k, k.toUpperCase()) })),
    { id: ";", label: lbl(";", ";") },
    { id: "'", label: lbl("'", isJis ? ":" : "'") },
    ...(isIso || isJis ? [{ id: "\\", label: lbl("\\", isJis ? "]" : "#") }] : []),
    { id: "enter", label: isIso || isJis ? "↵" : "return", grow: isIso || isJis ? 1.45 : 1.85 },
  ];

  const rowZ: KeyDef[] = [
    {
      id: "left_shift",
      genericId: "shift",
      label: "⇧",
      grow: isIso ? 1.35 : 2.35,
    },
    ...(isIso ? [{ id: "iso_extra", label: lbl("iso_extra", "<>") }] : []),
    ..."zxcvbnm".split("").map((k) => ({ id: k, label: lbl(k, k.toUpperCase()) })),
    { id: ",", label: lbl(",", ",") },
    { id: ".", label: lbl(".", ".") },
    { id: "/", label: lbl("/", "/") },
    ...(isJis ? [{ id: "jis_ro", label: "_" }] : []),
    {
      id: "right_shift",
      genericId: "shift",
      label: "⇧",
      grow: isJis ? 1.55 : 2.35,
    },
  ];

  const rowBottom: KeyDef[] = isWin
    ? [
        { id: "left_control", genericId: "control", label: "Ctrl", grow: 1.25 },
        { id: "fn", label: "Fn", grow: 1.0, firmwareOnly: true },
        { id: "left_command", genericId: "command", label: "Win", grow: 1.15 },
        { id: "left_option", genericId: "option", label: "Alt", grow: 1.15 },
        { id: "space", label: "Space", grow: 5.1 },
        { id: "right_option", genericId: "option", label: isIso ? "AltGr" : "Alt", grow: 1.15 },
        { id: "right_control", genericId: "control", label: "Ctrl", grow: 1.25 },
        { id: "left", label: "‹", grow: 0.85 },
        { id: "updown", label: "⇕", grow: 0.85 },
        { id: "right", label: "›", grow: 0.85 },
      ]
    : isJis
      ? [
          { id: "fn", label: "fn", sub: "🌐", grow: 1.0 },
          { id: "left_control", genericId: "control", label: "ctrl", sub: "⌃", grow: 1.0 },
          { id: "left_option", genericId: "option", label: "opt", sub: "⌥", grow: 1.0 },
          { id: "left_command", genericId: "command", label: "cmd", sub: "⌘", grow: 1.15 },
          { id: "eisuu", label: "英数", grow: 1.15 },
          { id: "space", label: "space", grow: 3.3 },
          { id: "kana", label: "かな", grow: 1.15 },
          { id: "right_command", genericId: "command", label: "cmd", sub: "⌘", grow: 1.15 },
          { id: "right_option", genericId: "option", label: "opt", sub: "⌥", grow: 1.0 },
          { id: "left", label: "‹", grow: 0.85 },
          { id: "updown", label: "⇕", grow: 0.85 },
          { id: "right", label: "›", grow: 0.85 },
        ]
      : [
          { id: "fn", label: "fn", sub: "🌐", grow: 1.05 },
          { id: "left_control", genericId: "control", label: "ctrl", sub: "⌃", grow: 1.1 },
          { id: "left_option", genericId: "option", label: "opt", sub: "⌥", grow: 1.1 },
          { id: "left_command", genericId: "command", label: "cmd", sub: "⌘", grow: 1.32 },
          { id: "space", label: "space", grow: 5.5 },
          { id: "right_command", genericId: "command", label: "cmd", sub: "⌘", grow: 1.32 },
          { id: "right_option", genericId: "option", label: "opt", sub: "⌥", grow: 1.1 },
          { id: "left", label: "‹", grow: 0.9 },
          { id: "updown", label: "⇕", grow: 0.9 },
          { id: "right", label: "›", grow: 0.9 },
        ];

  return [rowFn, rowNum, rowQ, rowA, rowZ, rowBottom];
}

function parseLitKeys(raw: string): { lit: Set<string>; isDouble: boolean } {
  const clean = raw.trim().toLowerCase();
  if (!clean) return { lit: new Set(), isDouble: false };
  const isDouble = clean.startsWith("double_");
  const body = isDouble ? clean.slice("double_".length) : clean;
  const lit = new Set<string>();
  for (const part of body.split("+")) {
    const t = part.trim();
    if (!t) continue;
    if (t === "left_option" || t === "left_opt" || t === "left_alt") lit.add("left_option");
    else if (t === "right_option" || t === "right_opt" || t === "right_alt") lit.add("right_option");
    else if (t === "left_command" || t === "left_cmd" || t === "left_win") lit.add("left_command");
    else if (t === "right_command" || t === "right_cmd" || t === "right_win") lit.add("right_command");
    else if (t === "left_control" || t === "left_ctrl") lit.add("left_control");
    else if (t === "right_control" || t === "right_ctrl") lit.add("right_control");
    else if (t === "left_shift") lit.add("left_shift");
    else if (t === "right_shift") lit.add("right_shift");
    else if (t === "alt" || t === "opt" || t === "option") lit.add("option");
    else if (t === "ctrl" || t === "control") lit.add("control");
    else if (t === "cmd" || t === "meta" || t === "super" || t === "win" || t === "command") lit.add("command");
    else if (t === "shift") lit.add("shift");
    else if (t === "fn" || t === "globe" || t === "function") lit.add("fn");
    else if (t === "return" || t === "enter") lit.add("enter");
    else if (t === "escape" || t === "esc") lit.add("esc");
    else if (t === "space" || t === " ") lit.add("space");
    else lit.add(t);
  }
  return { lit, isDouble };
}

function formatDetectedBadge(info: KeyboardLayoutInfo | null): string {
  if (!info) return "自动检测";
  const plat = info.platform === "windows" ? "视窗" : info.platform === "linux" ? "Linux" : "苹果";
  const ff = info.formFactor === "jis" ? "日式" : info.formFactor === "iso" ? "欧式" : "美式";
  const fam =
    info.layoutFamily === "azerty"
      ? "AZERTY"
      : info.layoutFamily === "qwertz"
        ? "QWERTZ"
        : info.inputSourceName || "QWERTY";
  return `${plat} · ${ff} · ${fam}`;
}

export function VirtualKeyboard({
  shortcut,
  activeLabel,
  layoutInfo = null,
  layoutOverride = "auto",
  onChangeLayoutOverride,
  expanded = true,
  onToggleExpanded,
}: {
  shortcut: string;
  activeLabel: string;
  layoutInfo?: KeyboardLayoutInfo | null;
  layoutOverride?: KeyboardLayoutOverride;
  onChangeLayoutOverride?: (next: KeyboardLayoutOverride) => void;
  expanded?: boolean;
  onToggleExpanded?: () => void;
}) {
  const { lit, isDouble } = useMemo(() => parseLitKeys(shortcut), [shortcut]);
  const { variant, platform } = useMemo(
    () => resolveKeyboardVariant(layoutOverride, layoutInfo),
    [layoutOverride, layoutInfo]
  );
  const rows = useMemo(
    () => buildRows(variant, layoutInfo?.keyLabels ?? {}),
    [variant, layoutInfo?.keyLabels]
  );
  const [hoveredSideByGroup, setHoveredSideByGroup] = useState<
    Record<string, "left" | "right">
  >({});

  useEffect(() => {
    setHoveredSideByGroup({});
  }, [shortcut, variant]);

  const getKeyHighlight = (k: KeyDef): "primary" | "alt" | "none" => {
    if (lit.has(k.id)) return "primary";
    if (k.genericId && lit.has(k.genericId)) {
      const side: "left" | "right" | null = k.id.startsWith("left_")
        ? "left"
        : k.id.startsWith("right_")
          ? "right"
          : null;
      if (!side) return "primary";
      const preferred = hoveredSideByGroup[k.genericId] ?? "left";
      return side === preferred ? "primary" : "alt";
    }
    return "none";
  };

  return (
    <div className="votype-card overflow-hidden">
      <div
        className={`flex flex-wrap items-center justify-between gap-2 px-3.5 py-2 ${
          expanded ? "border-b border-slate-100/90" : ""
        }`}
      >
        <div className="flex min-w-0 items-center gap-2">
          <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-[#235DE2]" />
          <span className="truncate text-[12px] font-semibold text-slate-800">
            键位实时预览 · {activeLabel}
          </span>
          <KeycapCombo raw={shortcut} size="xs" active platform={platform} />
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          {layoutInfo && (
            <span
              title={`系统检测输入源：${layoutInfo.inputSourceName}（${layoutInfo.inputSourceId}）`}
              className="hidden items-center gap-1 rounded-md bg-slate-100/90 px-2 py-0.5 text-[10.5px] font-medium text-slate-500 sm:inline-flex"
            >
              <Globe2 className="h-3 w-3 text-slate-400" strokeWidth={1.9} />
              {formatDetectedBadge(layoutInfo)}
            </span>
          )}

          {onChangeLayoutOverride && (
            <select
              aria-label="切换虚拟键盘布局"
              value={layoutOverride}
              onChange={(e) =>
                onChangeLayoutOverride(e.target.value as KeyboardLayoutOverride)
              }
              className="h-6 cursor-pointer rounded-md border border-slate-200/85 bg-white/95 px-1.5 text-[11px] font-medium text-slate-600 outline-none hover:border-slate-300 focus:border-[#235DE2]"
            >
              <option value="auto">自动识别布局</option>
              <option value="mac_ansi">苹果 · 美式 (ANSI)</option>
              <option value="mac_iso">苹果 · 欧式 (ISO)</option>
              <option value="mac_jis">苹果 · 日式 (JIS)</option>
              <option value="win_ansi">视窗 · 美式 (ANSI)</option>
              <option value="win_iso">视窗 · 欧式 (ISO)</option>
            </select>
          )}

          {onToggleExpanded && (
            <button
              type="button"
              onClick={onToggleExpanded}
              className="votype-press inline-flex h-6 cursor-pointer items-center gap-1 rounded-md border border-slate-200/80 bg-white/90 px-2 text-[11px] font-medium text-slate-600 hover:border-slate-300 hover:text-slate-900"
            >
              {expanded ? (
                <>
                  收起键盘
                  <ChevronUp className="h-3 w-3" strokeWidth={2} />
                </>
              ) : (
                <>
                  展开键盘
                  <ChevronDown className="h-3 w-3" strokeWidth={2} />
                </>
              )}
            </button>
          )}
        </div>
      </div>

      {expanded && (
        <div className="px-3.5 py-2.5">
          <div
            className="votype-vkb mx-auto max-w-[700px] select-none"
            aria-hidden="true"
            onMouseLeave={() => setHoveredSideByGroup({})}
          >
            <div className="grid gap-[4px]">
              {rows.map((row, rIdx) => (
                <div key={rIdx} className="flex gap-[4px]">
                  {row.map((k, kIdx) => {
                    const highlight = getKeyHighlight(k);
                    const isPrimary = highlight === "primary";
                    const isAlt = highlight === "alt";
                    const canSwap =
                      k.genericId != null &&
                      lit.has(k.genericId) &&
                      (k.id.startsWith("left_") || k.id.startsWith("right_"));
                    const keySide: "left" | "right" | null = k.id.startsWith("left_")
                      ? "left"
                      : k.id.startsWith("right_")
                        ? "right"
                        : null;
                    return (
                      <div
                        key={`${rIdx}-${k.id}-${kIdx}`}
                        data-key-id={k.id}
                        data-highlight={highlight}
                        onMouseEnter={
                          canSwap && k.genericId && keySide
                            ? () =>
                                setHoveredSideByGroup((prev) => ({
                                  ...prev,
                                  [k.genericId!]: keySide,
                                }))
                            : undefined
                        }
                        title={
                          k.firmwareOnly
                            ? "多数视窗与外接机械键盘的 Fn 由硬件固件内部处理，系统不可见；建议改绑右 Alt / 右 Ctrl"
                            : isAlt
                              ? "可选替代修饰键（左右任意一侧均可，无需同时按下）"
                              : undefined
                        }
                        style={{ flex: `${k.grow ?? 1} 1 0` }}
                        className={`votype-vkb-key relative flex flex-col items-center justify-center ${
                          rIdx === 0
                            ? "h-[20px] text-[8.5px]"
                            : "h-[28px] text-[10px]"
                        } font-medium leading-none ${
                          isPrimary
                            ? "votype-vkb-key-lit font-semibold"
                            : isAlt
                              ? "votype-vkb-key-alt cursor-pointer font-medium"
                              : k.firmwareOnly
                                ? "opacity-55"
                                : ""
                        }`}
                      >
                        {k.sub && (
                          <span className="mb-0.5 text-[9px] opacity-85">
                            {k.sub}
                          </span>
                        )}
                        <span className="truncate px-0.5">{k.label}</span>
                        {isPrimary && isDouble && (
                          <span className="absolute -top-1.5 -right-1 rounded-full bg-amber-400 px-1 text-[8.5px] font-bold text-slate-950 shadow-xs">
                            ×2
                          </span>
                        )}
                      </div>
                    );
                  })}
                </div>
              ))}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
