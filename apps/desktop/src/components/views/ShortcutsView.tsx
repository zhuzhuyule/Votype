import { useCallback, useEffect, useRef, useState } from "react";
import {
  AppWindow,
  ArrowUpRight,
  ClipboardPaste,
  Eye,
  Keyboard,
  Mic,
  MousePointerClick,
  PencilLine,
  Pointer,
  RefreshCw,
  ShieldCheck,
  Sparkles,
  Wrench,
} from "lucide-react";
import { desktopApi } from "../../api";
import type {
  AppSettings,
  KeyboardLayoutInfo,
  KeyboardLayoutOverride,
  PermissionStatus,
  ShortcutStatus,
} from "../../types";
import {
  ActionButton,
  HelpTip,
  KeycapCombo,
  PageHeader,
  SegmentedControl,
  SelectField,
  ShortcutRecorderSlot,
  StatusBadge,
  ToggleSwitch,
} from "../ui/Primitives";
import { resolveKeyboardVariant, VirtualKeyboard } from "../ui/VirtualKeyboard";

interface Props {
  settings: AppSettings;
  shortcutStatus: ShortcutStatus;
  permissions: PermissionStatus;
  onPatchSettings: (patch: Partial<AppSettings>) => void;
  onRequestPermission: (kind: "microphone" | "accessibility") => void;
  onRefreshPermissions: () => void;
}

const MAC_PRESETS = [
  { label: "Fn", value: "fn" },
  { label: "右 Option", value: "right_option" },
  { label: "双击 Control", value: "double_control" },
  { label: "Option + Space", value: "option+space" },
  { label: "Option + Z", value: "option+z" },
];

const MAC_JIS_PRESETS = [
  { label: "Fn", value: "fn" },
  { label: "かな", value: "kana" },
  { label: "右 Option", value: "right_option" },
  { label: "双击 Control", value: "double_control" },
  { label: "Option + Space", value: "option+space" },
];

const WIN_PRESETS = [
  { label: "右 Alt", value: "right_option" },
  { label: "右 Ctrl", value: "right_control" },
  { label: "双击 Ctrl", value: "double_control" },
  { label: "Alt + Space", value: "option+space" },
  { label: "Alt + Z", value: "option+z" },
];

type CaptureTarget =
  | "dictate"
  | "rewrite"
  | "popupEdit"
  | "assistant"
  | "pasteLast"
  | "openWorkbench";

function domActiveModifiers(e: KeyboardEvent): string[] {
  const mods: string[] = [];
  if (e.metaKey) mods.push("command");
  if (e.ctrlKey) mods.push("control");
  if (e.altKey) mods.push("option");
  if (e.shiftKey) mods.push("shift");
  return mods;
}

function domModifierName(e: KeyboardEvent): string | null {
  const side = e.location === 1 ? "left_" : e.location === 2 ? "right_" : "";
  if (e.key === "Control") return `${side}control`;
  if (e.key === "Alt") return `${side}option`;
  if (e.key === "Meta") return `${side}command`;
  if (e.key === "Shift") return `${side}shift`;
  if (e.key === "Fn") return "fn";
  return null;
}

function captureKeyCombo(e: KeyboardEvent): string | null {
  if (["Alt", "Control", "Meta", "Shift", "Fn", "Dead", "Process"].includes(e.key)) {
    return null;
  }
  const mods = domActiveModifiers(e);

  let key = "";
  if (e.code === "Space") key = "space";
  else if (e.code.startsWith("Key")) key = e.code.slice(3).toLowerCase();
  else if (e.code.startsWith("Digit")) key = e.code.slice(5);
  else if (/^F\d{1,2}$/.test(e.code)) key = e.code.toLowerCase();
  else if (e.code === "Enter" || e.code === "NumpadEnter") key = "enter";
  else if (e.code === "Tab") key = "tab";
  else if (e.code === "Backspace") key = "backspace";
  else if (e.code.startsWith("Arrow")) key = e.code.slice(5).toLowerCase();
  else if (e.key.length === 1) key = e.key.toLowerCase();

  if (!key) return null;
  if (mods.length === 0 && !/^f\d{1,2}$/.test(key)) return null;
  return [...mods, key].join("+");
}

function StatusDot({ active, label }: { active: boolean; label: string }) {
  return (
    <span
      title={label}
      className={`inline-block h-1.5 w-1.5 shrink-0 rounded-full ${
        active ? "bg-emerald-500" : "bg-amber-500"
      }`}
    />
  );
}

interface SecondaryCardDef {
  id: Exclude<CaptureTarget, "dictate">;
  title: string;
  description: string;
  shortcut: string;
  registered: boolean;
  icon: typeof Sparkles;
  iconBg: string;
  iconColor: string;
  extraAction?: { label: string; onClick: () => void };
}

export function ShortcutsView({
  settings,
  shortcutStatus,
  permissions,
  onPatchSettings,
  onRequestPermission,
  onRefreshPermissions,
}: Props) {
  const [capturing, setCapturing] = useState<CaptureTarget | null>(null);
  const [focusedTarget, setFocusedTarget] = useState<CaptureTarget>("dictate");
  const [keyboardExpanded, setKeyboardExpanded] = useState(true);
  const [layoutInfo, setLayoutInfo] = useState<KeyboardLayoutInfo | null>(null);
  const [liveKeys, setLiveKeys] = useState<string[]>([]);
  const [showGesturePad, setShowGesturePad] = useState(false);
  const [padHolding, setPadHolding] = useState(false);
  const [padElapsedMs, setPadElapsedMs] = useState(0);
  const [padVerdict, setPadVerdict] = useState<string | null>(null);
  const padStartRef = useRef<number | null>(null);
  const padRafRef = useRef<number | null>(null);

  const startGesturePad = () => {
    if (padStartRef.current !== null) return;
    padStartRef.current = performance.now();
    setPadHolding(true);
    setPadVerdict(null);
    const step = () => {
      if (padStartRef.current === null) return;
      setPadElapsedMs(Math.round(performance.now() - padStartRef.current));
      padRafRef.current = window.requestAnimationFrame(step);
    };
    padRafRef.current = window.requestAnimationFrame(step);
  };

  const finishGesturePad = () => {
    if (padStartRef.current === null) return;
    const ms = Math.round(performance.now() - padStartRef.current);
    padStartRef.current = null;
    if (padRafRef.current !== null) {
      window.cancelAnimationFrame(padRafRef.current);
      padRafRef.current = null;
    }
    setPadHolding(false);
    setPadElapsedMs(ms);
    const threshold = settings.holdThresholdMs ?? 300;
    if (settings.activationMode === "toggle") {
      setPadVerdict(`按压 ${ms}ms → 单击启停模式：立即切换开录/停录`);
    } else if (settings.activationMode === "hold") {
      setPadVerdict(
        ms >= threshold
          ? `按住 ${ms}ms（≥ ${threshold}ms）→ 有效按住说话，松手即停录上屏`
          : `仅按 ${ms}ms（< ${threshold}ms）→ 视为防误触取消，不会误录`
      );
    } else {
      setPadVerdict(
        ms >= threshold
          ? `长按 ${ms}ms（≥ ${threshold}ms）→ 松手即刻结束并上屏`
          : `短按 ${ms}ms（< ${threshold}ms）→ 进入免手按持续录音，说完再按结束`
      );
    }
  };

  useEffect(() => {
    let active = true;
    const refreshLayout = () => {
      void desktopApi.getKeyboardLayoutInfo().then((info) => {
        if (active) setLayoutInfo(info);
      });
    };
    refreshLayout();
    window.addEventListener("focus", refreshLayout);
    return () => {
      active = false;
      window.removeEventListener("focus", refreshLayout);
    };
  }, []);
  const [doubleTapCandidate, setDoubleTapCandidate] = useState<string | null>(null);
  const pendingTapTimerRef = useRef<number | null>(null);
  const pendingTapModRef = useRef<string | null>(null);
  const nativeTapSeenRef = useRef<boolean>(false);

  const clearPendingTap = useCallback(() => {
    if (pendingTapTimerRef.current !== null) {
      window.clearTimeout(pendingTapTimerRef.current);
      pendingTapTimerRef.current = null;
    }
    pendingTapModRef.current = null;
    setDoubleTapCandidate(null);
    setLiveKeys([]);
  }, []);

  const commitCapturedShortcut = useCallback(
    (target: CaptureTarget, combo: string) => {
      clearPendingTap();
      if (target === "dictate") {
        onPatchSettings({ dictateShortcut: combo });
      } else if (target === "rewrite") {
        onPatchSettings({ rewriteShortcut: combo });
      } else if (target === "popupEdit") {
        onPatchSettings({ popupEditShortcut: combo });
      } else if (target === "pasteLast") {
        onPatchSettings({ pasteLastShortcut: combo });
      } else if (target === "openWorkbench") {
        onPatchSettings({ openWorkbenchShortcut: combo });
      } else {
        onPatchSettings({ assistantShortcut: combo });
      }
      setCapturing(null);
    },
    [clearPendingTap, onPatchSettings]
  );

  const handleSoloModifierTap = useCallback(
    (target: CaptureTarget, mod: string) => {
      if (pendingTapModRef.current === mod && pendingTapTimerRef.current !== null) {
        commitCapturedShortcut(target, `double_${mod}`);
        return;
      }
      clearPendingTap();
      pendingTapModRef.current = mod;
      setDoubleTapCandidate(mod);
      pendingTapTimerRef.current = window.setTimeout(() => {
        commitCapturedShortcut(target, mod);
      }, 380);
    },
    [clearPendingTap, commitCapturedShortcut]
  );

  useEffect(() => {
    if (!capturing) {
      clearPendingTap();
      nativeTapSeenRef.current = false;
      void desktopApi.setShortcutRecordingMode(false);
      return;
    }

    const activeTarget = capturing;
    nativeTapSeenRef.current = false;
    let disposed = false;
    let committed = false;
    let unlistenNative: (() => void) | null = null;
    let domSoloMod: string | null = null;
    let domSoloDirty = false;

    const commitOnce = (combo: string) => {
      if (disposed || committed) return;
      committed = true;
      commitCapturedShortcut(activeTarget, combo);
    };

    void desktopApi.setShortcutRecordingMode(true);
    void desktopApi
      .listenShortcutCaptureEvents((ev) => {
        if (disposed || committed) return;
        nativeTapSeenRef.current = true;
        if (ev.kind === "cancel") {
          clearPendingTap();
          setCapturing(null);
          return;
        }
        if (ev.kind === "commit" && ev.shortcut) {
          commitOnce(ev.shortcut);
          return;
        }
        if (ev.kind === "modifier_down") {
          setDoubleTapCandidate(null);
          setLiveKeys(ev.activeModifiers);
          return;
        }
        if (ev.kind === "modifier_tap" && ev.modifier) {
          handleSoloModifierTap(activeTarget, ev.modifier);
        }
      })
      .then((fn) => {
        if (disposed) fn();
        else unlistenNative = fn;
      });

    // DOM keyboard listener runs in parallel for regular combos (e.g. Cmd+Opt+Ctrl+V) so
    // even if macOS restricts CGEventTap KeyDown without Input Monitoring, combos ALWAYS work!
    const onKeyDown = (e: KeyboardEvent) => {
      if (disposed || committed) return;
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") {
        clearPendingTap();
        setCapturing(null);
        return;
      }
      const mod = domModifierName(e);
      if (mod) {
        if (!nativeTapSeenRef.current) {
          const held = domActiveModifiers(e);
          if (!held.includes(mod)) held.push(mod);
          setDoubleTapCandidate(null);
          setLiveKeys(held);
          if (!e.repeat) {
            if (domSoloMod === null && held.length === 1) {
              domSoloMod = mod;
              domSoloDirty = false;
            } else {
              domSoloDirty = true;
            }
          }
        }
        return;
      }
      domSoloDirty = true;
      const combo = captureKeyCombo(e);
      if (!combo) return;
      commitOnce(combo);
    };

    const onKeyUp = (e: KeyboardEvent) => {
      if (disposed || committed || nativeTapSeenRef.current) return;
      const mod = domModifierName(e);
      if (mod) {
        const remaining = domActiveModifiers(e);
        setLiveKeys(remaining);
        if (domSoloMod === mod) {
          const clean = !domSoloDirty && remaining.length === 0;
          domSoloMod = null;
          domSoloDirty = false;
          if (clean) {
            e.preventDefault();
            e.stopPropagation();
            handleSoloModifierTap(activeTarget, mod);
          }
        }
      }
    };

    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("keyup", onKeyUp, true);
    return () => {
      disposed = true;
      clearPendingTap();
      unlistenNative?.();
      void desktopApi.setShortcutRecordingMode(false);
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("keyup", onKeyUp, true);
    };
  }, [capturing, clearPendingTap, commitCapturedShortcut, handleSoloModifierTap]);

  const anyUsesFn = [
    settings.dictateShortcut,
    settings.rewriteShortcut,
    settings.popupEditShortcut,
    settings.assistantShortcut,
    settings.pasteLastShortcut,
    settings.openWorkbenchShortcut,
  ].some((s) => (s ?? "").toLowerCase().includes("fn"));

  const secondaryCards: SecondaryCardDef[] = [
    {
      id: "openWorkbench",
      title: "打开 / 隐藏主窗口",
      description: "随时全局唤起 Votype 主工作台窗口；窗口已在前台时再按一次隐藏回后台。",
      shortcut: settings.openWorkbenchShortcut ?? "option+command+v",
      registered: shortcutStatus.openWorkbenchRegistered,
      icon: AppWindow,
      iconBg: "bg-slate-100",
      iconColor: "text-slate-700",
    },
    {
      id: "popupEdit",
      title: "听写后弹改写窗（先审后插）",
      description: "按此键听写完不直接上屏，而是先在当前屏幕正中弹出改写确认窗，微调后 ⌘+Enter 插入。",
      shortcut: settings.popupEditShortcut,
      registered: shortcutStatus.popupEditRegistered,
      icon: PencilLine,
      iconBg: "bg-blue-50",
      iconColor: "text-[#2563EB]",
    },
    {
      id: "rewrite",
      title: "选区原地改写",
      description: "选中任意软件文字后，直接口述修改指令原地替换，失败自动剪贴板兜底。",
      shortcut: settings.rewriteShortcut,
      registered: shortcutStatus.rewriteRegistered,
      icon: Sparkles,
      iconBg: "bg-indigo-50",
      iconColor: "text-indigo-600",
    },
    {
      id: "assistant",
      title: "看屏 OCR 助手",
      description: "静默识别当前屏幕并结合语音提问，在屏幕居中浮窗展示答案与一键复制/插入。",
      shortcut: settings.assistantShortcut,
      registered: shortcutStatus.assistantRegistered,
      icon: Eye,
      iconBg: "bg-sky-50",
      iconColor: "text-sky-600",
      extraAction: {
        label: "试看屏",
        onClick: () => void desktopApi.triggerScreenAssistant(),
      },
    },
    {
      id: "pasteLast",
      title: "快速粘贴最近识别",
      description: "随时将上一条听写或润色结果再次快速粘贴到当前外部软件光标位置。",
      shortcut: settings.pasteLastShortcut,
      registered: shortcutStatus.pasteLastRegistered,
      icon: ClipboardPaste,
      iconBg: "bg-emerald-50",
      iconColor: "text-emerald-600",
    },
  ];

  const activePreviewTarget = capturing ?? focusedTarget;
  const previewShortcutMap: Record<CaptureTarget, { label: string; combo: string }> = {
    dictate: { label: "全局听写主热键", combo: settings.dictateShortcut },
    rewrite: { label: "选区语音原地改写", combo: settings.rewriteShortcut },
    popupEdit: { label: "独立二次改写弹窗", combo: settings.popupEditShortcut },
    assistant: { label: "看屏助手问答", combo: settings.assistantShortcut },
    pasteLast: { label: "快速粘贴最近识别", combo: settings.pasteLastShortcut },
    openWorkbench: { label: "打开或切回工作台", combo: settings.openWorkbenchShortcut },
  };
  const previewMeta = previewShortcutMap[activePreviewTarget];

  const layoutOverride: KeyboardLayoutOverride =
    settings.keyboardLayoutOverride ?? "auto";
  const { platform: effectivePlatform, formFactor: effectiveFormFactor } =
    resolveKeyboardVariant(layoutOverride, layoutInfo);
  const presets =
    effectivePlatform === "windows" || effectivePlatform === "linux"
      ? WIN_PRESETS
      : effectiveFormFactor === "jis"
        ? MAC_JIS_PRESETS
        : MAC_PRESETS;

  const holdMs = settings.holdThresholdMs ?? 300;
  const heroTip = anyUsesFn
    ? "支持独立区分左右修饰键（如仅右 Option / 右 Command）、Fn 与单功能键（如 F13 / 日式 かな）。若外接机械键盘或视窗电脑按 Fn 无响应（硬件固件内部消化不向系统上报），建议直接点下方预设改绑「右 Option / 右 Alt」；若苹果键盘按 🌐 fn 弹出表情，可在「系统设置 → 键盘 → 按下 🌐 键时」设为「不执行任何操作」。"
    : "支持独立区分左右修饰键（如仅右 Option / 右 Command）、Fn 与单功能键（如 F13 / 日式 かな），按下即呼出悬浮胶囊听写，点击右侧键帽即可重新录制。";

  return (
    <div className="space-y-3">
      <PageHeader
        compact
        title="快捷键与触发手势"
        helpTip="点击任意键帽槽直接录制：支持单独按下或连敲两次 Fn / Control / Option / Command / Shift，以及任意组合键。"
        actions={
          shortcutStatus.dictateRegistered ? (
            <StatusBadge tone="success" dot>
              全局热键已生效
            </StatusBadge>
          ) : (
            <StatusBadge tone="warning" dot>
              热键冲突需改绑
            </StatusBadge>
          )
        }
      />

      {/* Multi-Platform & Multi-Country Virtual Keyboard Preview */}
      <VirtualKeyboard
        shortcut={
          capturing && liveKeys.length > 0
            ? liveKeys.join("+")
            : previewMeta.combo
        }
        activeLabel={previewMeta.label}
        layoutInfo={layoutInfo}
        layoutOverride={layoutOverride}
        onChangeLayoutOverride={(next) =>
          onPatchSettings({ keyboardLayoutOverride: next })
        }
        expanded={keyboardExpanded || capturing !== null}
        onToggleExpanded={() => setKeyboardExpanded((v) => !v)}
      />

      {/* Hero Card: Primary Global Dictation Shortcut (Full-featured, Compact 2-Row) */}
      <section
        className="votype-card"
        onMouseEnter={() => setFocusedTarget("dictate")}
      >
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-t-[14px] px-4 py-2.5">
          <div className="flex min-w-0 items-center gap-2.5">
            <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-[9px] bg-blue-50 text-[#235DE2] ring-1 ring-blue-100">
              <Keyboard className="h-4 w-4" strokeWidth={1.9} />
            </div>
            <div className="min-w-0">
              <div className="flex items-center gap-1.5">
                <h2 className="text-[14px] font-semibold tracking-[-0.015em] text-slate-900">
                  全局听写主热键
                </h2>
                <StatusDot
                  active={shortcutStatus.dictateRegistered}
                  label={shortcutStatus.dictateRegistered ? "已注册生效" : "存在冲突"}
                />
                <HelpTip content={heroTip} align="left" side="bottom" />
              </div>
              {shortcutStatus.dictateError ? (
                <p className="mt-0.5 text-[11.5px] text-amber-700">
                  注册冲突：{shortcutStatus.dictateError}
                </p>
              ) : (
                <p className="text-[11.5px] text-slate-500">
                  任意输入框呼出悬浮胶囊听写，点右侧键帽录制
                </p>
              )}
            </div>
          </div>

          <ShortcutRecorderSlot
            raw={settings.dictateShortcut}
            capturing={capturing === "dictate"}
            liveKeys={capturing === "dictate" ? liveKeys : []}
            doubleTapCandidate={capturing === "dictate" ? doubleTapCandidate : null}
            size="md"
            platform={effectivePlatform}
            ariaLabel="录制全局听写快捷键"
            onToggleCapture={() =>
              setCapturing(capturing === "dictate" ? null : "dictate")
            }
          />
        </div>

        {/* Integrated Preset Keycaps & Activation Controls */}
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-b-[14px] border-t border-slate-100 bg-slate-50/70 px-4 py-2">
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="text-[11px] font-medium text-slate-400">快速预设</span>
            {presets.map((p) => {
              const active = settings.dictateShortcut.toLowerCase() === p.value;
              return (
                <button
                  key={p.value}
                  type="button"
                  aria-label={p.label}
                  title={`切换为 ${p.label}`}
                  onClick={() => onPatchSettings({ dictateShortcut: p.value })}
                  className={`votype-press inline-flex items-center rounded-lg border px-1.5 py-0.5 transition-colors ${
                    active
                      ? "border-[#235DE2]/40 bg-blue-50/80 shadow-[0_1px_2px_rgba(35,93,226,0.08)]"
                      : "border-slate-200/80 bg-white/95 hover:border-slate-300 hover:bg-white"
                  }`}
                >
                  <KeycapCombo
                    raw={p.value}
                    size="xs"
                    active={active}
                    platform={effectivePlatform}
                  />
                </button>
              );
            })}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <div className="flex items-center gap-1">
              <SegmentedControl
                size="sm"
                ariaLabel="听写触发方式"
                value={
                  settings.activationMode === "hold"
                    ? "hold"
                    : settings.activationMode === "toggle"
                      ? "toggle"
                      : "smart"
                }
                onChange={(mode) => onPatchSettings({ activationMode: mode })}
                options={[
                  { value: "smart", label: "智能模式" },
                  { value: "toggle", label: "单击启停" },
                  { value: "hold", label: "按住说话" },
                ]}
              />
              <HelpTip
                align="right"
                side="bottom"
                content={`智能模式：短按松手（< ${holdMs}ms）持续录音，说完再按结束；长按说话（≥ ${holdMs}ms）松手即刻上屏。单击启停与按住说话则固定单一手势。`}
              />
            </div>

            <SelectField
              compact
              aria-label="长按触发阈值"
              title={
                settings.activationMode === "hold"
                  ? "按住说话模式下的防误触最小按住时长"
                  : "智能模式下区分「短按锁定」与「长按松手即停」的时长分界线"
              }
              value={holdMs}
              onChange={(e) =>
                onPatchSettings({ holdThresholdMs: Number(e.target.value) })
              }
              className="w-[114px]"
            >
              <option value={180}>分界 180ms</option>
              <option value={250}>分界 250ms</option>
              <option value={300}>分界 300ms</option>
              <option value={400}>分界 400ms</option>
              <option value={500}>分界 500ms</option>
            </SelectField>

            <button
              type="button"
              onClick={() => setShowGesturePad((v) => !v)}
              aria-expanded={showGesturePad}
              className={`votype-press inline-flex h-7 cursor-pointer items-center gap-1 rounded-lg border px-2 text-[11px] font-medium transition-colors ${
                showGesturePad
                  ? "border-[var(--accent-border)] bg-[var(--accent-soft)] text-[var(--accent)]"
                  : "border-slate-200/90 bg-white text-slate-600 hover:border-slate-300 hover:text-slate-900"
              }`}
            >
              试手感
            </button>
          </div>
        </div>

        {/* Optional Interactive Gesture Rhythm Tester */}
        {showGesturePad && (
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-b-[14px] border-t border-slate-100 bg-white/90 px-4 py-2.5 text-xs">
            <div className="flex items-center gap-2.5">
              <button
                type="button"
                onPointerDown={startGesturePad}
                onPointerUp={finishGesturePad}
                onPointerLeave={finishGesturePad}
                onKeyDown={(e) => {
                  if (e.key === " " && !e.repeat) {
                    e.preventDefault();
                    startGesturePad();
                  }
                }}
                onKeyUp={(e) => {
                  if (e.key === " ") {
                    e.preventDefault();
                    finishGesturePad();
                  }
                }}
                className={`votype-press inline-flex h-8 cursor-pointer items-center gap-2 rounded-lg border px-3 text-[12px] font-semibold select-none ${
                  padHolding
                    ? "border-[var(--accent)] bg-[var(--accent)] text-white shadow-sm"
                    : "border-slate-300 bg-slate-50 text-slate-800 hover:bg-slate-100"
                }`}
              >
                <span>{padHolding ? "按住中…松手看判定" : "按住此处或空格试手感"}</span>
                <span className="font-mono text-[11px] tabular-nums opacity-85">
                  {padElapsedMs}ms
                </span>
              </button>

              <div className="hidden w-28 sm:block">
                <div className="h-1.5 w-full overflow-hidden rounded-full bg-slate-200/80">
                  <div
                    className={`h-full rounded-full transition-all duration-75 ${
                      padElapsedMs >= holdMs
                        ? "bg-amber-500"
                        : "bg-[var(--accent)]"
                    }`}
                    style={{
                      width: `${Math.min(100, Math.round((padElapsedMs / Math.max(1, holdMs * 1.5)) * 100))}%`,
                    }}
                  />
                </div>
                <div className="mt-0.5 flex justify-between text-[9.5px] tabular-nums text-slate-400">
                  <span>短按</span>
                  <span>分界 {holdMs}ms</span>
                </div>
              </div>
            </div>

            <span className="text-[11.5px] font-medium text-slate-600">
              {padVerdict ??
                `短按（< ${holdMs}ms）与长按（≥ ${holdMs}ms）将实时反馈触发判定`}
            </span>
          </div>
        )}
      </section>

      {/* High-Density Unified 2-Column Workflow Shortcuts Panel */}
      <section className="votype-card">
        <div className="flex items-center justify-between rounded-t-[14px] border-b border-slate-100/90 px-4 py-2">
          <h2 className="text-[12.5px] font-semibold tracking-[-0.01em] text-slate-800">
            快捷工作流指令
          </h2>
          <span className="text-[11px] text-slate-400">
            点右侧键帽录制 · 悬停 ? 查看功能说明
          </span>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2">
          {secondaryCards.map((card, idx) => {
            const Icon = card.icon;
            const isRecording = capturing === card.id;
            const spanFullRow =
              secondaryCards.length % 2 === 1 && idx === secondaryCards.length - 1;
            const isLeftCol = !spanFullRow && idx % 2 === 0;
            const topBorderCls =
              idx === 0
                ? ""
                : idx === 1
                  ? "border-t border-slate-100/80 md:border-t-0"
                  : "border-t border-slate-100/80";
            return (
              <div
                key={card.id}
                onMouseEnter={() => setFocusedTarget(card.id)}
                className={`flex items-center justify-between gap-2.5 px-3.5 py-2.5 transition-colors duration-150 ${topBorderCls} ${
                  spanFullRow ? "rounded-b-[14px] md:col-span-2" : ""
                } ${isLeftCol ? "md:border-r md:border-slate-100/80" : ""} ${
                  isRecording
                    ? "bg-blue-50/70"
                    : focusedTarget === card.id
                      ? "bg-[#F5F8FF]/65"
                      : "hover:bg-slate-50/60"
                }`}
              >
                <div className="flex min-w-0 items-center gap-2">
                  <div
                    className={`flex h-7 w-7 shrink-0 items-center justify-center rounded-[7px] ${card.iconBg} ${card.iconColor}`}
                  >
                    <Icon className="h-3.5 w-3.5" strokeWidth={1.9} />
                  </div>
                  <span className="truncate text-[13px] font-medium text-slate-800">
                    {card.title}
                  </span>
                  <StatusDot
                    active={card.registered}
                    label={card.registered ? "已注册生效" : "未注册"}
                  />
                  <HelpTip
                    content={card.description}
                    align={isLeftCol || spanFullRow ? "left" : "right"}
                    side="top"
                  />
                  {card.extraAction && (
                    <button
                      type="button"
                      onClick={card.extraAction.onClick}
                      className="votype-press inline-flex shrink-0 items-center gap-0.5 rounded-md bg-blue-50/90 px-1.5 py-0.5 text-[11px] font-medium text-[#235DE2] hover:bg-blue-100/80"
                    >
                      {card.extraAction.label}
                      <ArrowUpRight className="h-2.5 w-2.5" strokeWidth={2} />
                    </button>
                  )}
                </div>

                <ShortcutRecorderSlot
                  raw={card.shortcut}
                  capturing={isRecording}
                  liveKeys={isRecording ? liveKeys : []}
                  doubleTapCandidate={isRecording ? doubleTapCandidate : null}
                  size="sm"
                  platform={effectivePlatform}
                  ariaLabel={`修改${card.title}快捷键`}
                  onToggleCapture={() =>
                    setCapturing(isRecording ? null : card.id)
                  }
                />
              </div>
            );
          })}
        </div>
      </section>

      {/* Bottom Compact 2-Column Row: Gestures & macOS System Permissions */}
      <div className="grid grid-cols-1 gap-3 lg:grid-cols-2">
        {/* Mouse & Cursor Gestures */}
        <section className="votype-card flex flex-col">
          <div className="flex items-center justify-between rounded-t-[14px] border-b border-slate-100/90 px-3.5 py-2">
            <div className="flex items-center gap-1.5">
              <MousePointerClick className="h-3.5 w-3.5 text-slate-500" strokeWidth={1.85} />
              <h2 className="text-[12.5px] font-semibold text-slate-800">
                鼠标与光标手势
              </h2>
            </div>
            <span className="text-[11px] text-slate-400">免键盘自然开录</span>
          </div>

          <div className="flex-1 divide-y divide-slate-100/80">
            <div className="flex items-center justify-between gap-2.5 px-3.5 py-2.5">
              <div className="flex min-w-0 items-center gap-1.5">
                <span className="truncate text-[13px] font-medium text-slate-800">
                  晃鼠悬浮球
                </span>
                <HelpTip
                  align="left"
                  side="top"
                  content="650ms 内快速左右折返 3~5 次，在指针旁呼出听写悬浮球，适合单手握鼠标场景。"
                />
              </div>
              <ToggleSwitch
                checked={settings.mouseShakeOrbEnabled}
                onChange={(v) => onPatchSettings({ mouseShakeOrbEnabled: v })}
                ariaLabel="开关晃鼠悬浮球"
              />
            </div>

            <div className="flex items-center justify-between gap-2.5 px-3.5 py-2.5">
              <div className="flex min-w-0 items-center gap-1.5">
                <Pointer className="h-3.5 w-3.5 shrink-0 text-slate-400" strokeWidth={1.85} />
                <span className="truncate text-[13px] font-medium text-slate-800">
                  I-Beam 光标连击开录
                </span>
                <HelpTip
                  align="left"
                  side="top"
                  content="在任意文本输入框内连续点击即可开录；点击悬浮胶囊停止钮、再次连击或按热键均可结束上屏，右键/Esc 取消。"
                />
              </div>
              <div className="flex shrink-0 items-center gap-2">
                <SelectField
                  compact
                  aria-label="I-Beam 连击次数"
                  title="避开双击选词，建议设为 3～5 次连击"
                  disabled={!settings.ibeamRapidClickEnabled}
                  value={settings.ibeamRapidClickCount ?? 3}
                  onChange={(e) =>
                    onPatchSettings({
                      ibeamRapidClickCount: Number(e.target.value),
                    })
                  }
                  className="w-[96px]"
                >
                  <option value={2}>连击 2 次</option>
                  <option value={3}>连击 3 次</option>
                  <option value={4}>连击 4 次</option>
                  <option value={5}>连击 5 次</option>
                  <option value={6}>连击 6 次</option>
                </SelectField>
                <ToggleSwitch
                  checked={settings.ibeamRapidClickEnabled}
                  onChange={(v) => onPatchSettings({ ibeamRapidClickEnabled: v })}
                  ariaLabel="开关 I-Beam 连击开录"
                />
              </div>
            </div>
          </div>
        </section>

        {/* macOS System Permissions */}
        <section className="votype-card flex flex-col">
          <div className="flex items-center justify-between rounded-t-[14px] border-b border-slate-100/90 px-3.5 py-2">
            <div className="flex items-center gap-1.5">
              <ShieldCheck className="h-3.5 w-3.5 text-slate-500" strokeWidth={1.85} />
              <h2 className="text-[12.5px] font-semibold text-slate-800">
                macOS 系统权限
              </h2>
            </div>
            <ActionButton size="sm" onClick={onRefreshPermissions}>
              <RefreshCw className="h-3 w-3" strokeWidth={2} />
              重新检测
            </ActionButton>
          </div>

          <div className="flex-1 divide-y divide-slate-100/80">
            <div className="flex items-center justify-between gap-2.5 px-3.5 py-2.5">
              <div className="flex min-w-0 items-center gap-2">
                <div className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md bg-slate-100 text-slate-600">
                  <Mic className="h-3.5 w-3.5" strokeWidth={1.85} />
                </div>
                <span className="truncate text-[13px] font-medium text-slate-800">
                  麦克风采集
                </span>
                <HelpTip
                  align="left"
                  side="top"
                  content={
                    permissions.microphoneGranted
                      ? "16 kHz 实时音频流已就绪，按下热键即可直接录音。"
                      : "需授权麦克风权限后方可开启实时语音采集。"
                  }
                />
              </div>

              <div className="flex shrink-0 items-center gap-1.5">
                {permissions.microphoneGranted ? (
                  <span className="inline-flex items-center gap-1.5 rounded-full bg-emerald-50/90 px-2.5 py-0.5 text-[11px] font-medium text-emerald-700 ring-1 ring-emerald-200/70">
                    <span className="h-1.5 w-1.5 rounded-full bg-emerald-500" />
                    已授权
                  </span>
                ) : (
                  <>
                    <button
                      type="button"
                      onClick={() => onRequestPermission("microphone")}
                      className="votype-press h-7 rounded-lg bg-[#235DE2] px-2.5 text-[11.5px] font-medium text-white hover:bg-[#1B4BC0]"
                    >
                      请求授权
                    </button>
                    <button
                      type="button"
                      onClick={() => desktopApi.openMacosPrivacy("microphone")}
                      className="votype-press h-7 rounded-lg border border-slate-200/90 bg-white px-2 text-[11.5px] font-medium text-slate-700 hover:bg-slate-50"
                    >
                      设置
                    </button>
                  </>
                )}
              </div>
            </div>

            <div className="flex items-center justify-between gap-2.5 px-3.5 py-2.5">
              <div className="flex min-w-0 items-center gap-2">
                <div className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md bg-slate-100 text-slate-600">
                  <Wrench className="h-3.5 w-3.5" strokeWidth={1.85} />
                </div>
                <span className="truncate text-[13px] font-medium text-slate-800">
                  辅助功能（自动上屏）
                </span>
                <HelpTip
                  align="left"
                  side="top"
                  content={
                    permissions.accessibilityGranted
                      ? "识别完成后自动安全粘贴到目标软件并无损还原原剪贴板。"
                      : "未授权时将自动复制到剪贴板兜底不吞字，建议开启以便自动上屏。"
                  }
                />
              </div>

              <div className="flex shrink-0 items-center gap-1.5">
                {permissions.accessibilityGranted ? (
                  <span className="inline-flex items-center gap-1.5 rounded-full bg-emerald-50/90 px-2.5 py-0.5 text-[11px] font-medium text-emerald-700 ring-1 ring-emerald-200/70">
                    <span className="h-1.5 w-1.5 rounded-full bg-emerald-500" />
                    已授权
                  </span>
                ) : (
                  <>
                    <button
                      type="button"
                      onClick={() => onRequestPermission("accessibility")}
                      className="votype-press h-7 rounded-lg bg-[#235DE2] px-2.5 text-[11.5px] font-medium text-white hover:bg-[#1B4BC0]"
                    >
                      请求授权
                    </button>
                    <button
                      type="button"
                      onClick={() => desktopApi.openMacosPrivacy("accessibility")}
                      className="votype-press h-7 rounded-lg border border-slate-200/90 bg-white px-2 text-[11.5px] font-medium text-slate-700 hover:bg-slate-50"
                    >
                      设置
                    </button>
                  </>
                )}
              </div>
            </div>
          </div>

          {permissions.signingHint && (
            <div className="rounded-b-[14px] border-t border-slate-100 bg-amber-50/60 px-3.5 py-2 text-[11px] leading-relaxed text-amber-900">
              {permissions.signingHint}
            </div>
          )}
        </section>
      </div>
    </div>
  );
}
