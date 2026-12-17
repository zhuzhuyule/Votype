import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ArrowLeft, Copy, CornerUpLeft, ShieldAlert, X } from "lucide-react";
import { desktopApi } from "./api";
import { CommandPalette } from "./components/CommandPalette";
import { Footer } from "./components/Footer";
import { ReviewDrawer } from "./components/ReviewDrawer";
import { NAV_ITEMS, type NavSection, Sidebar } from "./components/Sidebar";
import {
  FeedbackToast,
  type WorkspaceToastState,
} from "./components/ui/FeedbackToast";
import { VotypeLogo } from "./components/ui/VotypeLogo";
import { DashboardView } from "./components/views/DashboardView";
import { AppProfilesEditor } from "./components/views/AppProfilesEditor";
import { GeneralView } from "./components/views/GeneralView";
import {
  PromptsView,
  SystemView,
  VocabularyView,
} from "./components/views/GeneralAndProViews";
import { ModelsView } from "./components/views/ModelsView";
import { ShortcutsView } from "./components/views/ShortcutsView";
import { SummaryView } from "./components/views/SummaryView";
import type {
  AppSettings,
  BootstrapState,
  DictationEventPayload,
  HistoryEntry,
  HotwordRecord,
  LearningOverview,
  LegacyImportReport,
  PendingRecovery,
  ReviewSession,
  WorkbenchMode,
} from "./types";

export function App() {
  const [bootstrap, setBootstrap] = useState<BootstrapState | null>(null);
  const [history, setHistory] = useState<HistoryEntry[]>([]);
  const [hotwords, setHotwords] = useState<HotwordRecord[]>([]);
  const [learning, setLearning] = useState<LearningOverview>({
    rules: [],
    profiles: [],
    sampleCount: 0,
  });
  const [activeSection, setActiveSection] = useState<NavSection>("dashboard");
  const [sidebarCollapsed, setSidebarCollapsed] = useState(false);
  const [importReport, setImportReport] = useState<LegacyImportReport | null>(null);
  const [importing, setImporting] = useState(false);
  const [reviewSession, setReviewSession] = useState<ReviewSession | null>(null);
  const [liveEvent, setLiveEvent] = useState<DictationEventPayload | null>(null);
  const [sidebarAppFilter, setSidebarAppFilter] = useState<string | null>(null);
  const [sidebarDateFilter, setSidebarDateFilter] = useState<string | null>(null);
  const [commandPaletteOpen, setCommandPaletteOpen] = useState(false);
  const [pendingRecovery, setPendingRecovery] = useState<PendingRecovery | null>(null);
  const [recoveryBusy, setRecoveryBusy] = useState(false);
  const [toast, setToast] = useState<WorkspaceToastState | null>(null);
  const [pendingDeleteIds, setPendingDeleteIds] = useState<number[]>([]);
  const [returnOrigin, setReturnOrigin] = useState<{
    section: NavSection;
    scrollTop: number;
    entryId?: number;
    label: string;
  } | null>(null);
  const [restoredEntryId, setRestoredEntryId] = useState<number | null>(null);
  const [seedAppRule, setSeedAppRule] = useState<string | null>(null);
  const [seedVocabWord, setSeedVocabWord] = useState<string | null>(null);
  const deleteTimersRef = useRef<Map<number, number>>(new Map());
  const scrollRef = useRef<HTMLDivElement>(null);

  const showToast = useCallback(
    (
      message: string,
      opts?: {
        tone?: "success" | "info" | "warning";
        undoLabel?: string;
        onUndo?: () => void | Promise<void>;
      }
    ) => {
      setToast({
        id: Date.now() + Math.random(),
        message,
        tone: opts?.tone ?? "success",
        undoLabel: opts?.undoLabel,
        onUndo: opts?.onUndo,
      });
    },
    []
  );

  const loadAll = async () => {
    const [bs, hist, hw, lr] = await Promise.all([
      desktopApi.bootstrap(),
      desktopApi.listHistory(),
      desktopApi.listHotwords(),
      desktopApi.getLearningOverview(),
    ]);
    setBootstrap(bs);
    setHistory(hist);
    setHotwords(hw);
    setLearning(lr);
  };

  useEffect(() => {
    void loadAll();
    void desktopApi.getPendingRecovery().then(setPendingRecovery);
    let unlisten: (() => void) | null = null;
    let unlistenSettings: (() => void) | null = null;
    let unlistenRecovery: (() => void) | null = null;
    void desktopApi
      .listenDictationEvents((payload) => {
        setLiveEvent(payload);
        if (payload.phase === "done") {
          void loadAll();
        }
      })
      .then((fn) => {
        unlisten = fn;
      });
    void desktopApi
      .onSettingsChanged((nextSettings) => {
        setBootstrap((prev) => (prev ? { ...prev, settings: nextSettings } : prev));
      })
      .then((fn) => {
        unlistenSettings = fn;
      });
    void desktopApi
      .listenRecoveryEvents(
        (rec) => setPendingRecovery(rec),
        () => setPendingRecovery(null)
      )
      .then((fn) => {
        unlistenRecovery = fn;
      });
    return () => {
      unlisten?.();
      unlistenSettings?.();
      unlistenRecovery?.();
      for (const id of deleteTimersRef.current.values()) {
        window.clearTimeout(id);
      }
      deleteTimersRef.current.clear();
    };
  }, []);

  const refreshPermissions = async () => {
    const permissions = await desktopApi.getPermissionStatus();
    setBootstrap((prev) => (prev ? { ...prev, permissions } : prev));
  };

  const handleRequestPermission = async (kind: "microphone" | "accessibility") => {
    const permissions = await desktopApi.requestMacosPermission(kind);
    setBootstrap((prev) => (prev ? { ...prev, permissions } : prev));
  };

  // Auto-recheck macOS TCC permissions when returning from System Settings or while awaiting approval
  useEffect(() => {
    const onFocus = () => {
      void refreshPermissions();
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, []);

  const missingPermission =
    bootstrap != null &&
    (!bootstrap.permissions.microphoneGranted ||
      !bootstrap.permissions.accessibilityGranted);

  useEffect(() => {
    if (!missingPermission) return;
    const timer = window.setInterval(() => {
      void refreshPermissions();
    }, 1500);
    return () => window.clearInterval(timer);
  }, [missingPermission]);

  const navigateTo = (next: NavSection, keepReturnOrigin = false) => {
    setActiveSection(next);
    if (!keepReturnOrigin) {
      setReturnOrigin(null);
    }
    if (scrollRef.current) {
      scrollRef.current.scrollTop = 0;
    }
  };

  const handleReturnToOrigin = useCallback(() => {
    if (!returnOrigin) return;
    const origin = returnOrigin;
    setReturnOrigin(null);
    setActiveSection(origin.section);
    if (origin.entryId != null) {
      setRestoredEntryId(origin.entryId);
    }
    window.requestAnimationFrame(() => {
      if (scrollRef.current) {
        scrollRef.current.scrollTop = origin.scrollTop;
      }
    });
  }, [returnOrigin]);

  // Esc returns to the exact history entry/scroll position when jumped via "下次这样写"
  useEffect(() => {
    if (!returnOrigin || commandPaletteOpen || reviewSession) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      const tag = (document.activeElement?.tagName ?? "").toLowerCase();
      if (tag === "input" || tag === "textarea" || tag === "select") return;
      e.preventDefault();
      handleReturnToOrigin();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [commandPaletteOpen, handleReturnToOrigin, returnOrigin, reviewSession]);

  // Support Cmd/Ctrl + K command palette and Cmd/Ctrl + 1..9 quick section navigation
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (!(e.metaKey || e.ctrlKey) || e.altKey || e.shiftKey) return;
      if (e.key.toLowerCase() === "k") {
        e.preventDefault();
        setCommandPaletteOpen((v) => !v);
        return;
      }
      const target = NAV_ITEMS.find((i) => i.shortcutKey === e.key);
      if (!target) return;
      if (target.proOnly && bootstrap?.settings.workbenchMode !== "pro") return;
      e.preventDefault();
      navigateTo(target.id);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [activeSection, bootstrap?.settings.workbenchMode]);

  useEffect(() => {
    const theme = bootstrap?.settings.theme ?? "light";
    const apply = (dark: boolean) => {
      document.documentElement.classList.toggle("dark", dark);
    };
    if (theme === "dark") {
      apply(true);
      return;
    }
    if (theme === "system" && typeof window.matchMedia === "function") {
      const mq = window.matchMedia("(prefers-color-scheme: dark)");
      apply(mq.matches);
      const onChange = (ev: MediaQueryListEvent) => apply(ev.matches);
      mq.addEventListener("change", onChange);
      return () => mq.removeEventListener("change", onChange);
    }
    apply(false);
  }, [bootstrap?.settings.theme]);

  useEffect(() => {
    const skin = bootstrap?.settings.accentSkin ?? "cobalt";
    if (skin === "teal") {
      document.documentElement.dataset.skin = "teal";
    } else {
      delete document.documentElement.dataset.skin;
    }
  }, [bootstrap?.settings.accentSkin]);

  const visibleHistory = useMemo(
    () =>
      pendingDeleteIds.length === 0
        ? history
        : history.filter((h) => !pendingDeleteIds.includes(h.id)),
    [history, pendingDeleteIds]
  );

  if (!bootstrap) {
    return (
      <div className="flex h-full w-full flex-col items-center justify-center gap-3 bg-[var(--bg-canvas)] text-xs text-slate-400">
        <VotypeLogo size={38} className="animate-pulse drop-shadow-sm" />
        <span>正在初始化 Votype 微内核…</span>
      </div>
    );
  }

  const handlePatchSettings = async (patch: Partial<AppSettings>) => {
    const merged: AppSettings = { ...bootstrap.settings, ...patch };
    setBootstrap({ ...bootstrap, settings: merged });
    const saved = await desktopApi.saveSettings(merged);
    const [shortcutStatus, gatewayStatus] = await Promise.all([
      desktopApi.getShortcutStatus(),
      desktopApi.getGatewayStatus(),
    ]);
    setBootstrap((prev) =>
      prev ? { ...prev, settings: saved, shortcutStatus, gatewayStatus } : prev
    );
  };

  const handleToggleMode = (mode: WorkbenchMode) => {
    void handlePatchSettings({ workbenchMode: mode });
    if (mode === "simple") {
      const curr = NAV_ITEMS.find((i) => i.id === activeSection);
      if (curr?.proOnly) {
        navigateTo("dashboard");
      }
    }
  };

  const handleLegacyImport = async () => {
    setImporting(true);
    try {
      const report = await desktopApi.runLegacyImport();
      setImportReport(report);
      await loadAll();
    } finally {
      setImporting(false);
    }
  };

  const handleToggleDictation = () => {
    void desktopApi.toggleDictation();
  };

  const handleOpenReview = async (entry: HistoryEntry) => {
    const session = await desktopApi.openReview(
      entry.transcriptionText,
      entry.postProcessedText ?? entry.transcriptionText,
      entry.postProcessedText ?? entry.transcriptionText
    );
    setReviewSession(session);
  };

  const handleDeleteHistoryWithUndo = (entry: HistoryEntry) => {
    const entryId = entry.id;
    setPendingDeleteIds((prev) =>
      prev.includes(entryId) ? prev : [...prev, entryId]
    );
    const existingTimer = deleteTimersRef.current.get(entryId);
    if (existingTimer) window.clearTimeout(existingTimer);

    const timerId = window.setTimeout(() => {
      deleteTimersRef.current.delete(entryId);
      void desktopApi.deleteHistoryEntry(entryId).then(() => {
        setPendingDeleteIds((prev) => prev.filter((id) => id !== entryId));
        void loadAll();
      });
    }, 6200);
    deleteTimersRef.current.set(entryId, timerId);

    showToast("已删除这条听写记录", {
      tone: "info",
      undoLabel: "撤销",
      onUndo: () => {
        const t = deleteTimersRef.current.get(entryId);
        if (t) {
          window.clearTimeout(t);
          deleteTimersRef.current.delete(entryId);
        }
        setPendingDeleteIds((prev) => prev.filter((id) => id !== entryId));
      },
    });
  };

  const handleTuneAppRuleFromHistory = (appName: string, entryId: number) => {
    setReturnOrigin({
      section: "dashboard",
      scrollTop: scrollRef.current?.scrollTop ?? 0,
      entryId,
      label: `返回刚才的听写记录（${appName}）`,
    });
    if (bootstrap.settings.workbenchMode !== "pro") {
      void handlePatchSettings({ workbenchMode: "pro" });
    }
    setSeedAppRule(appName);
    navigateTo("appProfiles", true);
  };

  const handleAddWordFromHistory = (seedText: string, entryId: number) => {
    setReturnOrigin({
      section: "dashboard",
      scrollTop: scrollRef.current?.scrollTop ?? 0,
      entryId,
      label: "返回刚才的听写记录",
    });
    if (bootstrap.settings.workbenchMode !== "pro") {
      void handlePatchSettings({ workbenchMode: "pro" });
    }
    setSeedVocabWord(seedText);
    navigateTo("vocabulary", true);
  };

  const handleRetryRecoveryInsert = async () => {
    if (!pendingRecovery || recoveryBusy) return;
    setRecoveryBusy(true);
    try {
      const ok = await desktopApi.retryRecoveryInsert();
      if (ok) {
        setPendingRecovery(null);
        showToast(`已成功回到「${pendingRecovery.originApp}」写入文本`);
      } else {
        showToast(
          `未能自动切回「${pendingRecovery.originApp}」写入，可直接一键复制`,
          { tone: "warning" }
        );
      }
    } finally {
      setRecoveryBusy(false);
    }
  };

  const handleQuickInsertText = async (text: string): Promise<boolean> => {
    const trimmed = text.trim();
    if (!trimmed) return false;
    try {
      const res = await desktopApi.quickInsertText(trimmed);
      if (res.pasted) {
        showToast(
          res.targetApp
            ? `已快速插入到「${res.targetApp}」`
            : "已快速插入到上一个应用"
        );
        return true;
      }
      if (res.fallbackCopied) {
        showToast(
          res.targetApp
            ? `未能直接切回「${res.targetApp}」，已复制到剪贴板`
            : "未检测到上一个外部应用，已复制到剪贴板",
          { tone: "warning" }
        );
      }
      return false;
    } catch {
      navigator.clipboard?.writeText(trimmed).catch(() => {});
      showToast("快速插入受阻，已复制到剪贴板", { tone: "warning" });
      return false;
    }
  };

  const handleVoiceRewrite = async (instruction: string, currentText: string) => {
    const updated = await desktopApi.applyReviewRewrite(instruction, currentText);
    if (updated) {
      setReviewSession(updated);
    } else if (reviewSession) {
      const revised = `${currentText}（按指令「${instruction}」已调整）`;
      setReviewSession({
        ...reviewSession,
        activeText: revised,
        rewriteTurns: [...reviewSession.rewriteTurns, [instruction, revised]],
      });
    }
  };

  return (
    <div className="relative flex h-full w-full flex-col overflow-hidden bg-[var(--bg-canvas)] text-slate-900">
      <div className="flex min-h-0 flex-1 overflow-hidden">
        <Sidebar
          active={activeSection}
          collapsed={sidebarCollapsed}
          mode={bootstrap.settings.workbenchMode}
          uiLanguage={bootstrap.settings.uiLanguage}
          history={visibleHistory}
          selectedAppFilter={sidebarAppFilter}
          selectedDateFilter={sidebarDateFilter}
          onSelect={navigateTo}
          onToggleMode={handleToggleMode}
          onOpenCommandPalette={() => setCommandPaletteOpen(true)}
          onQuickFilterApp={(appName) => setSidebarAppFilter(appName)}
          onQuickFilterDate={(iso) => setSidebarDateFilter(iso)}
        />

        <main
          ref={scrollRef}
          className="relative min-h-0 flex-1 overflow-y-auto overscroll-contain bg-[var(--bg-canvas)]"
        >
          <div
            key={activeSection}
            className="animate-view-fade mx-auto w-full max-w-[980px] px-7 py-5"
          >
            {/* Cross-view return breadcrumb when jumped from history "下次这样写 / 加词典" */}
            {returnOrigin && activeSection !== returnOrigin.section && (
              <div className="mb-3.5 flex items-center justify-between rounded-xl border border-[var(--accent-border)] bg-[var(--accent-soft)]/70 px-3.5 py-2 text-xs">
                <button
                  type="button"
                  onClick={handleReturnToOrigin}
                  className="votype-press inline-flex cursor-pointer items-center gap-1.5 font-medium text-[var(--accent)] hover:underline"
                >
                  <ArrowLeft className="h-3.5 w-3.5" strokeWidth={2} />
                  <span>{returnOrigin.label}</span>
                  <kbd className="votype-kbd-sm ml-1">Esc</kbd>
                </button>
                <span className="text-[11px] text-slate-500">
                  改完即生效，按 Esc 回到原位
                </span>
              </div>
            )}

            {/* Window-drift / Safe-insert Recovery Card (prevents pasting into wrong app) */}
            {pendingRecovery && (
              <section
                role="alert"
                aria-label="未上屏文本保护恢复卡"
                className="mb-4 rounded-[14px] border border-amber-200/90 bg-amber-50/85 p-3.5 text-xs text-amber-950 shadow-[0_2px_10px_-4px_rgba(180,83,9,0.16)]"
              >
                <div className="flex flex-wrap items-start justify-between gap-3">
                  <div className="flex min-w-0 flex-1 items-start gap-2.5">
                    <ShieldAlert
                      className="mt-0.5 h-4 w-4 shrink-0 text-amber-600"
                      strokeWidth={2}
                    />
                    <div className="min-w-0 flex-1 space-y-1.5">
                      <div className="flex flex-wrap items-center gap-2 font-semibold">
                        <span>已保护听写文本 · 防误粘贴拦截</span>
                        <span className="rounded-md bg-white/80 px-1.5 py-0.5 text-[11px] font-medium text-amber-800 ring-1 ring-amber-200/80">
                          原窗口：{pendingRecovery.originApp}
                        </span>
                      </div>
                      <p className="text-[11.5px] leading-relaxed text-amber-900/85">
                        {pendingRecovery.reason}
                      </p>
                      <div className="max-h-24 overflow-y-auto rounded-lg border border-amber-200/70 bg-white/90 px-3 py-2 text-[12.5px] leading-relaxed text-slate-800">
                        {pendingRecovery.text}
                      </div>
                    </div>
                  </div>
                  <button
                    type="button"
                    aria-label="关闭恢复卡"
                    onClick={() => {
                      setPendingRecovery(null);
                      void desktopApi.dismissPendingRecovery();
                    }}
                    className="rounded-md p-1 text-amber-700/70 hover:bg-amber-100 hover:text-amber-900"
                  >
                    <X className="h-3.5 w-3.5" />
                  </button>
                </div>
                <div className="mt-2.5 flex flex-wrap items-center justify-end gap-2">
                  <button
                    type="button"
                    onClick={() => {
                      navigator.clipboard
                        ?.writeText(pendingRecovery.text)
                        .catch(() => {});
                      showToast("已复制保留的听写文本");
                    }}
                    className="votype-press inline-flex h-7 cursor-pointer items-center gap-1 rounded-lg border border-amber-300/90 bg-white px-2.5 text-[11.5px] font-medium text-amber-900 hover:bg-amber-100/50"
                  >
                    <Copy className="h-3 w-3" />
                    一键复制
                  </button>
                  {pendingRecovery.originPid > 0 && (
                    <button
                      type="button"
                      disabled={recoveryBusy}
                      onClick={() => void handleRetryRecoveryInsert()}
                      className="votype-press inline-flex h-7 cursor-pointer items-center gap-1 rounded-lg bg-[var(--accent)] px-3 text-[11.5px] font-semibold text-white hover:bg-[var(--accent-hover)] disabled:opacity-55"
                    >
                      <CornerUpLeft className="h-3 w-3" />
                      {recoveryBusy
                        ? "正在切回…"
                        : `回到「${pendingRecovery.originApp}」写入`}
                    </button>
                  )}
                </div>
              </section>
            )}

            {activeSection === "dashboard" && (
              <DashboardView
                bootstrap={bootstrap}
                history={visibleHistory}
                importReport={importReport}
                importing={importing}
                liveEvent={liveEvent}
                onSearchHistory={async (q, opts) =>
                  setHistory(await desktopApi.listHistory(q, opts))
                }
                onTriggerLegacyImport={handleLegacyImport}
                onToggleDictation={handleToggleDictation}
                onOpenReview={handleOpenReview}
                onJumpShortcuts={() => navigateTo("shortcuts")}
                onRequestPermission={handleRequestPermission}
                onRefreshPermissions={refreshPermissions}
                onRefreshAll={() => void loadAll()}
                onPatchSettings={handlePatchSettings}
                externalAppFilter={sidebarAppFilter}
                externalDateFilter={sidebarDateFilter}
                initialPickedId={restoredEntryId}
                onClearExternalFilters={() => {
                  setSidebarAppFilter(null);
                  setSidebarDateFilter(null);
                }}
                onDeleteEntry={handleDeleteHistoryWithUndo}
                onQuickInsert={handleQuickInsertText}
                onTuneAppRule={handleTuneAppRuleFromHistory}
                onAddToDictionary={handleAddWordFromHistory}
              />
            )}

            {activeSection === "summary" && <SummaryView />}

            {activeSection === "shortcuts" && (
              <ShortcutsView
                settings={bootstrap.settings}
                shortcutStatus={bootstrap.shortcutStatus}
                permissions={bootstrap.permissions}
                onPatchSettings={handlePatchSettings}
                onRequestPermission={handleRequestPermission}
                onRefreshPermissions={refreshPermissions}
              />
            )}

            {activeSection === "models" && (
              <ModelsView
                bootstrap={bootstrap}
                onPatchSettings={handlePatchSettings}
                onRefreshAll={() => void loadAll()}
              />
            )}

            {activeSection === "general" && (
              <GeneralView
                bootstrap={bootstrap}
                importReport={importReport}
                importing={importing}
                onPatchSettings={handlePatchSettings}
                onTriggerLegacyImport={handleLegacyImport}
              />
            )}

            {activeSection === "prompts" && (
              <PromptsView
                bootstrap={bootstrap}
                onPatchSettings={handlePatchSettings}
              />
            )}

            {activeSection === "appProfiles" && (
              <AppProfilesEditor
                settings={bootstrap.settings}
                onPatchSettings={handlePatchSettings}
                onReload={loadAll}
                seedAppName={seedAppRule}
                onConsumedSeed={() => setSeedAppRule(null)}
                onNotify={(msg, onUndo) =>
                  showToast(msg, {
                    tone: onUndo ? "info" : "success",
                    undoLabel: onUndo ? "撤销" : undefined,
                    onUndo,
                  })
                }
              />
            )}

            {activeSection === "vocabulary" && (
              <VocabularyView
                hotwords={hotwords}
                learning={learning}
                onConfirmProfile={async (scope) => {
                  await desktopApi.confirmProfile(scope);
                  setLearning(await desktopApi.getLearningOverview());
                  showToast(`已确认启用「${scope}」偏好画像`);
                }}
                onRefreshHotwords={async () => {
                  setHotwords(await desktopApi.listHotwords());
                }}
                seedWordText={seedVocabWord}
                onConsumedSeed={() => setSeedVocabWord(null)}
                onNotify={(msg) => showToast(msg)}
              />
            )}

            {activeSection === "system" && (
              <SystemView
                bootstrap={bootstrap}
                onPatchSettings={handlePatchSettings}
                onRefreshAll={() => void loadAll()}
              />
            )}
          </div>

          <FeedbackToast toast={toast} onDismiss={() => setToast(null)} />
        </main>
      </div>

      <Footer
        bootstrap={bootstrap}
        sidebarCollapsed={sidebarCollapsed}
        liveEvent={liveEvent}
        onToggleSidebar={() => setSidebarCollapsed((v) => !v)}
        onPatchSettings={handlePatchSettings}
        onToggleDictation={handleToggleDictation}
      />

      {reviewSession && (
        <ReviewDrawer
          session={reviewSession}
          onClose={() => setReviewSession(null)}
          onVoiceRewrite={handleVoiceRewrite}
        />
      )}

      <CommandPalette
        open={commandPaletteOpen}
        settings={bootstrap.settings}
        onClose={() => setCommandPaletteOpen(false)}
        onNavigate={navigateTo}
        onToggleDictation={handleToggleDictation}
        onToggleMode={handleToggleMode}
        onPatchSettings={handlePatchSettings}
        onTriggerAssistant={() => void desktopApi.triggerScreenAssistant()}
      />
    </div>
  );
}

export default App;
