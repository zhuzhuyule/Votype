import React from "react";
import { ChevronDown, HelpCircle } from "lucide-react";

/* ──────────────────────────────────────────────────────────────────────────
 * HelpTip — Quiet '?' hover/focus tooltip to keep workbench surfaces dense & clean
 * ────────────────────────────────────────────────────────────────────────── */
export function HelpTip({
  content,
  align = "center",
  side = "top",
}: {
  content: React.ReactNode;
  align?: "left" | "center" | "right";
  side?: "top" | "bottom";
}) {
  const alignCls =
    align === "left"
      ? "left-0"
      : align === "right"
        ? "right-0"
        : "left-1/2 -translate-x-1/2";
  const sideCls = side === "bottom" ? "top-full mt-1.5" : "bottom-full mb-1.5";

  return (
    <span className="group/tip relative inline-flex shrink-0 items-center">
      <button
        type="button"
        aria-label="查看功能说明"
        className="inline-flex h-4 w-4 cursor-help items-center justify-center rounded-full text-slate-400 transition-colors hover:bg-slate-100 hover:text-slate-600 focus-visible:text-[#235DE2]"
      >
        <HelpCircle className="h-[13px] w-[13px]" strokeWidth={1.9} />
      </button>
      <span
        role="tooltip"
        className={`pointer-events-none invisible absolute z-40 w-[236px] rounded-[10px] border border-slate-200/90 bg-white/96 px-2.5 py-2 text-left text-[11.5px] leading-relaxed font-normal text-slate-600 opacity-0 shadow-[0_10px_28px_-8px_rgba(15,23,42,0.2),0_0_0_1px_rgba(15,23,42,0.04)] backdrop-blur-md transition-all duration-150 group-focus-within/tip:visible group-focus-within/tip:opacity-100 group-hover/tip:visible group-hover/tip:opacity-100 dark:border-slate-700/90 dark:bg-[#1e222b]/96 dark:text-slate-200 ${alignCls} ${sideCls}`}
      >
        {content}
      </span>
    </span>
  );
}

/* ──────────────────────────────────────────────────────────────────────────
 * PageHeader — Consistent top rhythm across every workbench view
 * ────────────────────────────────────────────────────────────────────────── */
interface PageHeaderProps {
  title: string;
  description?: string;
  helpTip?: React.ReactNode;
  compact?: boolean;
  actions?: React.ReactNode;
}

export function PageHeader({
  title,
  description,
  helpTip,
  compact = false,
  actions,
}: PageHeaderProps) {
  return (
    <header
      className={`flex flex-wrap items-center justify-between gap-3 border-b border-[var(--border-subtle)] ${
        compact ? "pb-2.5" : "pb-3.5"
      }`}
    >
      <div className="min-w-0">
        <div className="flex items-center gap-1.5">
          <h1
            className={`font-semibold tracking-[-0.024em] text-slate-900 ${
              compact ? "text-[17.5px]" : "text-[19px]"
            }`}
          >
            {title}
          </h1>
          {helpTip && <HelpTip content={helpTip} align="left" side="bottom" />}
        </div>
        {description && (
          <p className="mt-0.5 text-[12px] leading-relaxed text-slate-500">
            {description}
          </p>
        )}
      </div>
      {actions && <div className="flex flex-wrap items-center gap-2">{actions}</div>}
    </header>
  );
}

/* ──────────────────────────────────────────────────────────────────────────
 * ActionButton — Calibrated 28px / 32px neutral & accent button primitives
 * ────────────────────────────────────────────────────────────────────────── */
interface ActionButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: "primary" | "secondary" | "subtle" | "danger";
  size?: "sm" | "md";
}

export function ActionButton({
  variant = "secondary",
  size = "md",
  className = "",
  type = "button",
  ...rest
}: ActionButtonProps) {
  const height = size === "sm" ? "h-7 px-2.5 text-[11.5px] rounded-[7px]" : "h-8 px-3 text-[12px] rounded-[9px]";
  const skin =
    variant === "primary"
      ? "bg-gradient-to-b from-[#2f6df0] to-[#235de2] text-white font-semibold shadow-[0_1px_2.5px_rgba(35,93,226,0.28),inset_0_1px_0_rgba(255,255,255,0.22)] hover:from-[#2660e0] hover:to-[#1b4bc0]"
      : variant === "danger"
        ? "bg-gradient-to-b from-rose-500 to-rose-600 text-white font-semibold shadow-[0_1px_2.5px_rgba(225,29,72,0.26),inset_0_1px_0_rgba(255,255,255,0.2)] hover:from-rose-600 hover:to-rose-700"
        : variant === "subtle"
          ? "bg-blue-50/90 text-[#235DE2] font-medium ring-1 ring-blue-200/50 hover:bg-blue-100/80"
          : "border border-slate-200/90 bg-white/95 text-slate-700 font-medium shadow-[0_1px_1.5px_rgba(15,23,42,0.035),inset_0_1px_0_rgba(255,255,255,0.9)] hover:border-slate-300/95 hover:bg-slate-50/90";

  return (
    <button
      type={type}
      {...rest}
      className={`votype-press inline-flex shrink-0 cursor-pointer items-center justify-center gap-1.5 disabled:cursor-not-allowed disabled:opacity-50 ${height} ${skin} ${className}`}
    />
  );
}

/* ──────────────────────────────────────────────────────────────────────────
 * StatusBadge — Unified semantic status pill (with optional live dot)
 * ────────────────────────────────────────────────────────────────────────── */
export function StatusBadge({
  tone = "neutral",
  dot = false,
  children,
}: {
  tone?: "success" | "warning" | "info" | "danger" | "neutral";
  dot?: boolean;
  children: React.ReactNode;
}) {
  const styles: Record<string, { pill: string; dot: string }> = {
    success: {
      pill: "bg-emerald-50/95 text-emerald-700 ring-1 ring-emerald-200/75",
      dot: "bg-emerald-500",
    },
    warning: {
      pill: "bg-amber-50/95 text-amber-800 ring-1 ring-amber-200/80",
      dot: "bg-amber-500",
    },
    info: {
      pill: "bg-blue-50/95 text-[#2563EB] ring-1 ring-blue-200/75",
      dot: "bg-[#2563EB]",
    },
    danger: {
      pill: "bg-rose-50/95 text-rose-700 ring-1 ring-rose-200/80",
      dot: "bg-rose-500",
    },
    neutral: {
      pill: "bg-slate-100/90 text-slate-600 ring-1 ring-slate-200/70",
      dot: "bg-slate-400",
    },
  };
  const s = styles[tone];
  return (
    <span
      className={`inline-flex shrink-0 items-center gap-1.5 rounded-full px-2.5 py-0.5 text-[11px] font-medium ${s.pill}`}
    >
      {dot && <span className={`h-1.5 w-1.5 rounded-full ${s.dot}`} />}
      {children}
    </span>
  );
}

/* ──────────────────────────────────────────────────────────────────────────
 * SegmentedControl — Tactile neutral segmented pill shared across all views
 * ────────────────────────────────────────────────────────────────────────── */
export interface SegmentOption<T extends string> {
  value: T;
  label: string;
  icon?: React.ReactNode;
}

export function SegmentedControl<T extends string>({
  options,
  value,
  onChange,
  size = "md",
  ariaLabel,
  asTabs = false,
}: {
  options: readonly SegmentOption<T>[];
  value: T;
  onChange: (next: T) => void;
  size?: "sm" | "md";
  ariaLabel?: string;
  asTabs?: boolean;
}) {
  const outer = size === "sm" ? "h-7 p-[2px] rounded-[8px]" : "h-8 p-[3px] rounded-[10px]";
  const inner = size === "sm" ? "px-2.5 text-[11.5px] rounded-[6px]" : "px-3 text-[12px] rounded-[7px]";

  return (
    <div
      role={asTabs ? "tablist" : "group"}
      aria-label={ariaLabel}
      className={`inline-flex items-center border border-black/[0.05] bg-slate-200/60 ${outer}`}
    >
      {options.map((opt) => {
        const active = opt.value === value;
        return (
          <button
            key={opt.value}
            type="button"
            role={asTabs ? "tab" : undefined}
            aria-selected={asTabs ? active : undefined}
            onClick={() => onChange(opt.value)}
            className={`votype-press inline-flex h-full cursor-pointer items-center gap-1.5 font-medium transition-colors ${inner} ${
              active
                ? "bg-white text-slate-900 shadow-[0_1px_2px_rgba(15,23,42,0.09)]"
                : "text-slate-500 hover:text-slate-800"
            }`}
          >
            {opt.icon}
            <span>{opt.label}</span>
          </button>
        );
      })}
    </div>
  );
}

/* ──────────────────────────────────────────────────────────────────────────
 * CalloutBanner — Unified contextual banner (info / warning / success / danger)
 * ────────────────────────────────────────────────────────────────────────── */
export function CalloutBanner({
  tone = "info",
  icon: Icon,
  title,
  description,
  actions,
}: {
  tone?: "info" | "warning" | "success" | "danger";
  icon?: React.ComponentType<{ className?: string; strokeWidth?: number }>;
  title?: React.ReactNode;
  description?: React.ReactNode;
  actions?: React.ReactNode;
}) {
  const skin: Record<string, { box: string; icon: string }> = {
    info: {
      box: "bg-blue-50/55 text-slate-800 ring-1 ring-blue-200/75",
      icon: "text-[#2563EB]",
    },
    warning: {
      box: "bg-amber-50/75 text-amber-950 ring-1 ring-amber-200/85",
      icon: "text-amber-600",
    },
    success: {
      box: "bg-emerald-50/65 text-emerald-950 ring-1 ring-emerald-200/80",
      icon: "text-emerald-600",
    },
    danger: {
      box: "bg-rose-50/75 text-rose-950 ring-1 ring-rose-200/80",
      icon: "text-rose-600",
    },
  };
  const s = skin[tone];
  return (
    <div
      className={`votype-card flex flex-wrap items-center justify-between gap-3 px-4 py-3 text-xs ${s.box}`}
    >
      <div className="flex min-w-0 flex-1 items-start gap-2.5">
        {Icon && <Icon className={`mt-0.5 h-4 w-4 shrink-0 ${s.icon}`} strokeWidth={1.9} />}
        <div className="min-w-0 space-y-0.5">
          {title && <div className="font-semibold">{title}</div>}
          {description && <div className="text-[11.5px] leading-relaxed opacity-85">{description}</div>}
        </div>
      </div>
      {actions && <div className="flex shrink-0 items-center gap-1.5">{actions}</div>}
    </div>
  );
}

/* ──────────────────────────────────────────────────────────────────────────
 * EmptyState — Quiet, structured empty placeholder
 * ────────────────────────────────────────────────────────────────────────── */
export function EmptyState({
  icon: Icon,
  title,
  description,
  action,
}: {
  icon?: React.ComponentType<{ className?: string; strokeWidth?: number }>;
  title: string;
  description?: string;
  action?: React.ReactNode;
}) {
  return (
    <div className="flex flex-col items-center justify-center px-6 py-10 text-center">
      {Icon && (
        <div className="mb-3 flex h-10 w-10 items-center justify-center rounded-xl bg-slate-100 text-slate-400 ring-1 ring-slate-200/70">
          <Icon className="h-5 w-5" strokeWidth={1.7} />
        </div>
      )}
      <div className="text-[13px] font-medium text-slate-700">{title}</div>
      {description && (
        <p className="mt-1 max-w-sm text-[12px] leading-relaxed text-slate-400">
          {description}
        </p>
      )}
      {action && <div className="mt-3.5">{action}</div>}
    </div>
  );
}

interface SettingsGroupProps {
  title: string;
  description?: string;
  actions?: React.ReactNode;
  children: React.ReactNode;
}

export function SettingsGroup({
  title,
  description,
  actions,
  children,
}: SettingsGroupProps) {
  return (
    <section className="votype-card overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-slate-100/90 px-5 py-3.5">
        <div className="min-w-0">
          <h2 className="text-[14px] font-semibold tracking-[-0.01em] text-slate-900">
            {title}
          </h2>
          {description && (
            <p className="mt-0.5 text-[12px] text-slate-500">{description}</p>
          )}
        </div>
        {actions && <div className="shrink-0">{actions}</div>}
      </div>
      <div className="divide-y divide-slate-100/80">{children}</div>
    </section>
  );
}

interface SettingRowProps {
  icon?: React.ComponentType<{ className?: string; strokeWidth?: number }>;
  title: string;
  description?: string;
  children: React.ReactNode;
  disabled?: boolean;
}

export function SettingRow({
  icon: Icon,
  title,
  description,
  children,
  disabled = false,
}: SettingRowProps) {
  return (
    <div
      className={`flex flex-wrap items-center justify-between gap-4 px-5 py-3.5 transition-colors duration-150 hover:bg-slate-50/75 ${
        disabled ? "opacity-50" : ""
      }`}
    >
      <div className="flex min-w-0 flex-1 items-start gap-3">
        {Icon && (
          <div className="mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-[8px] bg-slate-100/90 text-slate-600 ring-1 ring-black/[0.04]">
            <Icon className="h-[14.5px] w-[14.5px]" strokeWidth={1.85} />
          </div>
        )}
        <div className="min-w-0 flex-1">
          <div className="text-[13.5px] font-medium text-slate-900">{title}</div>
          {description && (
            <p className="mt-0.5 max-w-[60ch] text-[12px] leading-relaxed text-slate-500">
              {description}
            </p>
          )}
        </div>
      </div>
      <div className="shrink-0">{children}</div>
    </div>
  );
}

interface ToggleSwitchProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  ariaLabel?: string;
  disabled?: boolean;
}

export function ToggleSwitch({
  checked,
  onChange,
  ariaLabel,
  disabled = false,
}: ToggleSwitchProps) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={ariaLabel}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={`relative inline-flex h-[22px] w-[38px] shrink-0 cursor-pointer items-center rounded-full p-[2px] transition-colors duration-150 disabled:cursor-not-allowed disabled:opacity-50 ${
        checked
          ? "bg-[#2563EB] shadow-[inset_0_1px_2px_rgba(0,0,0,0.12)]"
          : "bg-slate-200/95 shadow-[inset_0_1px_2px_rgba(15,23,42,0.08)]"
      }`}
    >
      <span
        className={`inline-block h-[18px] w-[18px] rounded-full bg-white shadow-[0_1px_2px_rgba(15,23,42,0.2)] transition-transform duration-150 [transition-timing-function:cubic-bezier(0.23,1,0.32,1)] ${
          checked ? "translate-x-[16px]" : "translate-x-0"
        }`}
      />
    </button>
  );
}

interface SelectFieldProps extends React.SelectHTMLAttributes<HTMLSelectElement> {
  compact?: boolean;
  leadingIcon?: React.ReactNode;
}

export function SelectField({
  compact = false,
  leadingIcon,
  className = "",
  children,
  ...rest
}: SelectFieldProps) {
  return (
    <div
      className={`relative inline-flex items-center rounded-lg border border-slate-200/90 bg-white transition-colors duration-150 hover:border-slate-300 focus-within:border-[#2563EB] focus-within:ring-2 focus-within:ring-[#2563EB]/15 ${
        compact ? "h-7" : "h-8"
      } ${className}`}
    >
      {leadingIcon && (
        <span className="pointer-events-none flex items-center pl-2.5">
          {leadingIcon}
        </span>
      )}
      <select
        {...rest}
        className={`h-full w-full cursor-pointer appearance-none bg-transparent pr-7 text-[12px] font-medium text-slate-700 outline-none disabled:cursor-not-allowed disabled:opacity-50 ${
          leadingIcon ? "pl-1.5" : "pl-2.5"
        }`}
      >
        {children}
      </select>
      <ChevronDown
        className="pointer-events-none absolute right-2 h-3.5 w-3.5 text-slate-400"
        strokeWidth={2}
      />
    </div>
  );
}

interface KeyToken {
  symbol: string;
  readable: string;
  wide?: boolean;
}

export type KeycapPlatform = "macos" | "windows" | "linux";

function parseKeyToken(part: string, platform: KeycapPlatform = "macos"): KeyToken {
  const p = part.trim().toLowerCase();
  const isMac = platform === "macos";
  if (p === "fn" || p === "function" || p === "globe") {
    return isMac
      ? { symbol: "🌐 fn", readable: "Fn", wide: true }
      : { symbol: "Fn", readable: "Fn" };
  }
  if (p === "left_option" || p === "left_opt" || p === "left_alt") {
    return isMac
      ? { symbol: "左⌥", readable: "左 Option", wide: true }
      : { symbol: "左Alt", readable: "左 Alt", wide: true };
  }
  if (p === "right_option" || p === "right_opt" || p === "right_alt") {
    return isMac
      ? { symbol: "右⌥", readable: "右 Option", wide: true }
      : { symbol: "右Alt", readable: "右 Alt", wide: true };
  }
  if (p === "left_command" || p === "left_cmd" || p === "left_meta" || p === "left_win") {
    return isMac
      ? { symbol: "左⌘", readable: "左 Command", wide: true }
      : { symbol: "左Win", readable: "左 Win", wide: true };
  }
  if (p === "right_command" || p === "right_cmd" || p === "right_meta" || p === "right_win") {
    return isMac
      ? { symbol: "右⌘", readable: "右 Command", wide: true }
      : { symbol: "右Win", readable: "右 Win", wide: true };
  }
  if (p === "left_control" || p === "left_ctrl") {
    return isMac
      ? { symbol: "左⌃", readable: "左 Control", wide: true }
      : { symbol: "左Ctrl", readable: "左 Ctrl", wide: true };
  }
  if (p === "right_control" || p === "right_ctrl") {
    return isMac
      ? { symbol: "右⌃", readable: "右 Control", wide: true }
      : { symbol: "右Ctrl", readable: "右 Ctrl", wide: true };
  }
  if (p === "left_shift") {
    return { symbol: "左⇧", readable: "左 Shift", wide: true };
  }
  if (p === "right_shift") {
    return { symbol: "右⇧", readable: "右 Shift", wide: true };
  }
  if (p === "option" || p === "alt") {
    return isMac
      ? { symbol: "⌥", readable: "Option" }
      : { symbol: "Alt", readable: "Alt" };
  }
  if (p === "command" || p === "cmd" || p === "super" || p === "meta" || p === "win") {
    return isMac
      ? { symbol: "⌘", readable: "Command" }
      : platform === "windows"
        ? { symbol: "Win", readable: "Win" }
        : { symbol: "Super", readable: "Super" };
  }
  if (p === "control" || p === "ctrl") {
    return isMac
      ? { symbol: "⌃", readable: "Control" }
      : { symbol: "Ctrl", readable: "Ctrl" };
  }
  if (p === "shift") return { symbol: "⇧", readable: "Shift" };
  if (p === "eisuu") return { symbol: "英数", readable: "英数", wide: true };
  if (p === "kana") return { symbol: "かな", readable: "かな", wide: true };
  if (p === "space") return { symbol: "Space", readable: "Space", wide: true };
  if (p === "enter" || p === "return") return { symbol: "↵", readable: "Return" };
  if (p === "escape" || p === "esc") return { symbol: "⎋", readable: "Esc" };
  if (p === "tab") return { symbol: "⇥", readable: "Tab" };
  if (p === "backspace" || p === "delete") return { symbol: "⌫", readable: "Delete" };
  if (p === "arrowup" || p === "up") return { symbol: "↑", readable: "Up" };
  if (p === "arrowdown" || p === "down") return { symbol: "↓", readable: "Down" };
  if (p === "arrowleft" || p === "left") return { symbol: "←", readable: "Left" };
  if (p === "arrowright" || p === "right") return { symbol: "→", readable: "Right" };
  const label = p.length === 1 ? p.toUpperCase() : part.trim().toUpperCase();
  return { symbol: label, readable: label };
}

const DOUBLE_TAP_MODIFIER_TOKENS = new Set([
  "fn",
  "function",
  "globe",
  "control",
  "ctrl",
  "left_control",
  "right_control",
  "left_ctrl",
  "right_ctrl",
  "option",
  "alt",
  "left_option",
  "right_option",
  "left_opt",
  "right_opt",
  "left_alt",
  "right_alt",
  "command",
  "cmd",
  "left_command",
  "right_command",
  "left_cmd",
  "right_cmd",
  "shift",
  "left_shift",
  "right_shift",
]);

function parseDoubleTapModifier(raw: string, platform: KeycapPlatform = "macos"): KeyToken | null {
  const trimmed = raw.trim().toLowerCase();
  const rest = trimmed.startsWith("double_")
    ? trimmed.slice("double_".length)
    : trimmed.startsWith("double+")
      ? trimmed.slice("double+".length)
      : null;
  if (!rest) return null;
  if (DOUBLE_TAP_MODIFIER_TOKENS.has(rest)) {
    return parseKeyToken(rest, platform);
  }
  return null;
}

export function formatShortcutTooltip(raw: string, platform: KeycapPlatform = "macos"): string {
  const dbl = parseDoubleTapModifier(raw, platform);
  if (dbl) {
    return `双击 ${dbl.readable}`;
  }
  const parts = raw
    .split("+")
    .map((p) => p.trim())
    .filter(Boolean);
  if (parts.length === 0) return "未设置";
  return parts.map((p) => parseKeyToken(p, platform).readable).join(" + ");
}

/** Renders a shortcut string (e.g. "option+space", "right_option", "fn", "double_control") as tactile keycaps. */
export function KeycapCombo({
  raw,
  capturing = false,
  liveKeys = [],
  doubleTapCandidate = null,
  size = "md",
  active = false,
  platform = "macos",
}: {
  raw: string;
  capturing?: boolean;
  liveKeys?: string[];
  doubleTapCandidate?: string | null;
  size?: "xs" | "sm" | "md" | "lg";
  active?: boolean;
  platform?: KeycapPlatform;
}) {
  const sizeClass =
    size === "xs"
      ? "votype-keycap-xs"
      : size === "sm"
        ? "votype-keycap-sm"
        : size === "lg"
          ? "votype-keycap-lg"
          : "";
  const gapClass =
    size === "xs" ? "gap-[3px]" : size === "lg" ? "gap-[6px]" : "gap-[4px]";

  if (capturing) {
    if (doubleTapCandidate) {
      const tok = parseKeyToken(doubleTapCandidate, platform);
      return (
        <span
          className={`inline-flex items-center ${gapClass}`}
          title="380ms 内再按一次设为双击，不按则设为单键"
        >
          <kbd
            aria-hidden="true"
            className={`votype-keycap votype-keycap-active ${sizeClass} ${tok.wide ? "votype-keycap-wide" : ""}`}
          >
            {tok.symbol}
          </kbd>
          <span className="inline-flex h-[18px] items-center rounded-md bg-blue-100/90 px-1 text-[10px] font-semibold text-[#1D4ED8] tabular-nums">
            ×2?
          </span>
        </span>
      );
    }

    if (liveKeys.length > 0) {
      return (
        <span className={`inline-flex items-center ${gapClass}`}>
          {liveKeys.map((k, idx) => {
            const tok = parseKeyToken(k, platform);
            return (
              <kbd
                key={`${k}-${idx}`}
                aria-hidden="true"
                className={`votype-keycap votype-keycap-active ${sizeClass} ${tok.wide ? "votype-keycap-wide" : ""}`}
              >
                {tok.symbol}
              </kbd>
            );
          })}
          <span className="ml-0.5 h-1.5 w-1.5 animate-pulse rounded-full bg-[#2563EB]" />
        </span>
      );
    }

    return (
      <span
        className={`inline-flex items-center gap-1.5 font-medium text-[#2563EB] ${
          size === "lg" ? "px-1.5 text-[12px]" : "px-1 text-[11px]"
        }`}
      >
        <span className="h-1.5 w-1.5 animate-pulse rounded-full bg-[#2563EB]" />
        <span>按键</span>
        <kbd className="votype-kbd-sm text-slate-500">⎋</kbd>
      </span>
    );
  }

  const dbl = parseDoubleTapModifier(raw, platform);
  if (dbl) {
    const fullLabel = `双击 ${dbl.readable}`;
    return (
      <span
        className={`relative inline-flex items-center ${gapClass}`}
        aria-label={fullLabel}
        title={`${fullLabel}（快速连按两次）`}
      >
        <span className="sr-only">{fullLabel}</span>
        <kbd
          aria-hidden="true"
          className={`votype-keycap ${sizeClass} ${dbl.wide ? "votype-keycap-wide" : ""} ${
            active ? "votype-keycap-active" : ""
          }`}
        >
          {dbl.symbol}
        </kbd>
        <span
          aria-hidden="true"
          className={`inline-flex items-center justify-center rounded-md font-semibold tabular-nums ${
            active
              ? "bg-blue-100/90 text-[#1D4ED8]"
              : "bg-slate-200/80 text-slate-600"
          } ${
            size === "xs"
              ? "h-[16px] px-1 text-[9.5px]"
              : size === "lg"
                ? "h-[24px] px-1.5 text-[11.5px]"
                : "h-[19px] px-1 text-[10px]"
          }`}
        >
          ×2
        </span>
      </span>
    );
  }

  const parts = raw
    .split("+")
    .map((p) => p.trim())
    .filter(Boolean);
  if (parts.length === 0) {
    return <span className="px-1 text-xs text-slate-400">未设置</span>;
  }

  const tokens = parts.map((p) => parseKeyToken(p, platform));
  const fullLabel = tokens.map((t) => t.readable).join(" + ");

  return (
    <span
      className={`relative inline-flex items-center ${gapClass}`}
      aria-label={fullLabel}
      title={fullLabel}
    >
      <span className="sr-only">{fullLabel}</span>
      {tokens.map((tok, idx) => (
        <kbd
          key={`${tok.readable}-${idx}`}
          aria-hidden="true"
          className={`votype-keycap ${sizeClass} ${tok.wide ? "votype-keycap-wide" : ""} ${
            active ? "votype-keycap-active" : ""
          }`}
        >
          {tok.symbol}
        </kbd>
      ))}
    </span>
  );
}

/** Tactile recessed keycap slot: click directly to record a new shortcut (Raycast / macOS Settings style). */
export function ShortcutRecorderSlot({
  raw,
  capturing,
  liveKeys = [],
  doubleTapCandidate = null,
  onToggleCapture,
  size = "sm",
  ariaLabel,
  platform = "macos",
}: {
  raw: string;
  capturing: boolean;
  liveKeys?: string[];
  doubleTapCandidate?: string | null;
  onToggleCapture: () => void;
  size?: "sm" | "md" | "lg";
  ariaLabel?: string;
  platform?: KeycapPlatform;
}) {
  const readable = formatShortcutTooltip(raw, platform);
  return (
    <button
      type="button"
      onClick={onToggleCapture}
      aria-label={
        ariaLabel ?? (capturing ? "取消录制快捷键" : `修改快捷键，当前 ${readable}`)
      }
      title={
        capturing
          ? "直接按下单键（区分左右修饰键）、双击或任意组合键，按 Esc 取消"
          : `${readable} · 点击重新录制`
      }
      className={`votype-keyslot group ${size === "lg" ? "votype-keyslot-lg" : ""} ${
        capturing ? "votype-keyslot-recording" : ""
      }`}
    >
      <KeycapCombo
        raw={raw}
        capturing={capturing}
        liveKeys={liveKeys}
        doubleTapCandidate={doubleTapCandidate}
        size={size}
        platform={platform}
      />
    </button>
  );
}
