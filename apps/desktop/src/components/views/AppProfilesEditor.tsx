import { useEffect, useState } from "react";
import { Plus, Trash2, X } from "lucide-react";
import { desktopApi } from "../../api";
import type { AppSettings, PerAppRule, TitleRule } from "../../types";
import {
  ActionButton,
  PageHeader,
  SelectField,
  SettingsGroup,
} from "../ui/Primitives";
import { PencilGuardBar } from "../ui/PencilGuardBar";
import { RuleSimulatorCard } from "./RuleSimulatorCard";

interface Props {
  settings: AppSettings;
  onPatchSettings: (patch: Partial<AppSettings>) => void;
  onReload: () => Promise<void>;
  seedAppName?: string | null;
  onConsumedSeed?: () => void;
  onNotify?: (message: string, onUndo?: () => void | Promise<void>) => void;
}

export function AppProfilesEditor({
  settings,
  onPatchSettings,
  onReload,
  seedAppName = null,
  onConsumedSeed,
  onNotify,
}: Props) {
  const [installedApps, setInstalledApps] = useState<string[]>([]);
  const [editing, setEditing] = useState<PerAppRule | null>(null);
  const [editingSnapshot, setEditingSnapshot] = useState<string>("");
  const [guardOpen, setGuardOpen] = useState(false);
  const [customAppInput, setCustomAppInput] = useState("");
  const [newTitlePattern, setNewTitlePattern] = useState("");
  const [newTitlePolicy, setNewTitlePolicy] = useState("always");
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    void desktopApi.listInstalledMacosApps().then(setInstalledApps);
  }, []);

  const beginEditRule = (rule: PerAppRule) => {
    setEditing(rule);
    setEditingSnapshot(JSON.stringify(rule));
    setGuardOpen(false);
  };

  useEffect(() => {
    if (!seedAppName) return;
    const trimmed = seedAppName.trim();
    if (!trimmed) return;
    const existing = settings.perAppRules.find((r) =>
      r.apps.some((a) => a.toLowerCase() === trimmed.toLowerCase())
    );
    if (existing) {
      beginEditRule({ ...existing, apps: [...existing.apps], titleRules: [...(existing.titleRules ?? [])] });
    } else {
      beginEditRule({
        id: `rule_${Date.now()}`,
        name: `${trimmed} 专属规则`,
        apps: [trimmed],
        reviewPolicy: "always",
        promptId: null,
        translateToEnglish: false,
        disableSelectionClipboardFallback: false,
        titleRules: [],
      });
    }
    onConsumedSeed?.();
  }, [seedAppName]);

  const openNewRule = () => {
    beginEditRule({
      id: `rule_${Date.now()}`,
      name: "",
      apps: [],
      reviewPolicy: "always",
      promptId: null,
      translateToEnglish: false,
      disableSelectionClipboardFallback: false,
      titleRules: [],
    });
  };

  const requestCancelEdit = () => {
    if (editing && JSON.stringify(editing) !== editingSnapshot) {
      setGuardOpen(true);
      return;
    }
    setEditing(null);
    setGuardOpen(false);
  };

  const handleSaveRule = async () => {
    if (!editing || !editing.name.trim() || editing.apps.length === 0) return;
    setSaving(true);
    try {
      const savedName = editing.name.trim();
      await desktopApi.upsertPerAppRule(editing);
      setEditing(null);
      setGuardOpen(false);
      await onReload();
      onNotify?.(`已保存分应用规则「${savedName}」`);
    } finally {
      setSaving(false);
    }
  };

  const handleDeleteRule = async (ruleId: string) => {
    const removed = settings.perAppRules.find((r) => r.id === ruleId);
    await desktopApi.deletePerAppRule(ruleId);
    if (editing?.id === ruleId) {
      setEditing(null);
      setGuardOpen(false);
    }
    await onReload();
    if (removed) {
      onNotify?.(`已删除规则「${removed.name}」`, async () => {
        await desktopApi.upsertPerAppRule(removed);
        await onReload();
      });
    }
  };

  const toggleApp = (appName: string) => {
    if (!editing) return;
    const exists = editing.apps.includes(appName);
    setEditing({
      ...editing,
      apps: exists
        ? editing.apps.filter((a) => a !== appName)
        : [...editing.apps, appName],
    });
  };

  const addCustomApp = () => {
    const trimmed = customAppInput.trim();
    if (!trimmed || !editing) return;
    if (!editing.apps.includes(trimmed)) {
      setEditing({ ...editing, apps: [...editing.apps, trimmed] });
    }
    setCustomAppInput("");
  };

  const addTitleSubRule = () => {
    const pat = newTitlePattern.trim();
    if (!pat || !editing) return;
    const nextRule: TitleRule = {
      id: `tr_${Date.now()}`,
      pattern: pat,
      matchType: "contains",
      reviewPolicy: newTitlePolicy,
      promptId: null,
    };
    setEditing({
      ...editing,
      titleRules: [...(editing.titleRules ?? []), nextRule],
    });
    setNewTitlePattern("");
  };

  const updateRuleQuick = (ruleId: string, patch: Partial<PerAppRule>) => {
    const next = settings.perAppRules.map((r) =>
      r.id === ruleId ? { ...r, ...patch } : r
    );
    onPatchSettings({ perAppRules: next });
  };

  return (
    <div className="space-y-5">
      <PageHeader
        title="分应用规则管理"
        description="支持从本机已安装软件勾选应用、配置窗口标题子规则、一键切换直插/弹窗编辑与自动中译英。"
        actions={
          <ActionButton variant="primary" onClick={openNewRule} className="px-3.5">
            <Plus className="h-3.5 w-3.5" strokeWidth={2.2} />
            新建应用规则
          </ActionButton>
        }
      />

      {/* Interactive Rule Simulator + 3-Layer Precedence Proof Sheet */}
      <RuleSimulatorCard settings={settings} installedApps={installedApps} />

      {/* Inline Create / Edit Card */}
      {editing && (
        <section className="votype-card space-y-4 border border-blue-200/80 p-5">
          <div className="flex items-center justify-between">
            <h2 className="text-[14px] font-semibold text-slate-900">
              {settings.perAppRules.some((r) => r.id === editing.id)
                ? "编辑分应用规则"
                : "新建分应用规则"}
            </h2>
            <button
              type="button"
              onClick={() => setEditing(null)}
              className="votype-press rounded-lg p-1 text-slate-400 hover:bg-slate-100 hover:text-slate-700"
            >
              <X className="h-4 w-4" />
            </button>
          </div>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
            <input
              type="text"
              value={editing.name}
              onChange={(e) => setEditing({ ...editing, name: e.target.value })}
              placeholder="规则名称，如：研发终端组"
              className="h-8 rounded-lg border border-slate-200/90 bg-white px-3 text-xs"
            />
            <SelectField
              value={editing.reviewPolicy}
              onChange={(e) =>
                setEditing({ ...editing, reviewPolicy: e.target.value })
              }
            >
              <option value="never">直接自动粘贴上屏</option>
              <option value="always">弹出独立二次改写窗</option>
            </SelectField>
            <SelectField
              value={editing.promptId ?? ""}
              onChange={(e) =>
                setEditing({
                  ...editing,
                  promptId: e.target.value || null,
                })
              }
            >
              <option value="">跟随默认提示词</option>
              {settings.prompts.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </SelectField>
          </div>

          {/* Installed macOS App Picker */}
          <div className="space-y-2">
            <div className="text-[12px] font-medium text-slate-700">
              关联应用（已选 {editing.apps.length} 个）
            </div>
            <div className="flex flex-wrap gap-1.5">
              {editing.apps.map((a) => (
                <span
                  key={a}
                  className="inline-flex items-center gap-1 rounded-full bg-blue-50 px-2.5 py-0.5 text-[11.5px] font-medium text-[#2563EB]"
                >
                  {a}
                  <button
                    type="button"
                    onClick={() => toggleApp(a)}
                    className="hover:text-blue-900"
                  >
                    <X className="h-3 w-3" />
                  </button>
                </span>
              ))}
            </div>
            <div className="flex gap-2">
              <input
                type="text"
                value={customAppInput}
                onChange={(e) => setCustomAppInput(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    addCustomApp();
                  }
                }}
                placeholder="输入应用名（如 cmux、Cursor、微信）回车添加…"
                className="h-8 flex-1 rounded-lg border border-slate-200/90 bg-slate-50/70 px-3 text-xs focus:bg-white"
              />
              <button
                type="button"
                onClick={addCustomApp}
                className="votype-press h-8 rounded-lg border border-slate-200/90 bg-white px-3 text-xs font-medium text-slate-700 hover:bg-slate-50"
              >
                添加
              </button>
            </div>
            {installedApps.length > 0 && (
              <div className="flex max-h-24 flex-wrap gap-1.5 overflow-y-auto rounded-lg bg-slate-50/90 p-2">
                {installedApps.slice(0, 32).map((appName) => {
                  const active = editing.apps.includes(appName);
                  return (
                    <button
                      key={appName}
                      type="button"
                      onClick={() => toggleApp(appName)}
                      className={`votype-press rounded-md border px-2 py-0.5 text-[11px] transition-colors ${
                        active
                          ? "border-[#2563EB] bg-blue-50 text-[#2563EB]"
                          : "border-slate-200/80 bg-white text-slate-600 hover:border-slate-300"
                      }`}
                    >
                      {appName}
                    </button>
                  );
                })}
              </div>
            )}
          </div>

          {/* Window Title Sub-rules */}
          <div className="space-y-2 border-t border-slate-100 pt-3">
            <div className="text-[12px] font-medium text-slate-700">
              窗口标题子规则（可选：匹配特定窗口标题覆盖复核策略）
            </div>
            {(editing.titleRules ?? []).map((tr) => (
              <div
                key={tr.id}
                className="flex items-center justify-between rounded-lg bg-slate-50 px-3 py-1.5 text-xs"
              >
                <span className="text-slate-700">
                  标题含 <strong>{tr.pattern}</strong> →{" "}
                  {tr.reviewPolicy === "always" ? "弹出编辑窗" : "直接上屏"}
                </span>
                <button
                  type="button"
                  onClick={() =>
                    setEditing({
                      ...editing,
                      titleRules: (editing.titleRules ?? []).filter(
                        (x) => x.id !== tr.id
                      ),
                    })
                  }
                  className="text-slate-400 hover:text-rose-600"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              </div>
            ))}
            <div className="flex flex-wrap gap-2">
              <input
                type="text"
                value={newTitlePattern}
                onChange={(e) => setNewTitlePattern(e.target.value)}
                placeholder="窗口标题关键词，如：AI-Mail、PR"
                className="h-8 min-w-[180px] flex-1 rounded-lg border border-slate-200/90 bg-white px-3 text-xs"
              />
              <SelectField
                value={newTitlePolicy}
                onChange={(e) => setNewTitlePolicy(e.target.value)}
              >
                <option value="always">弹出编辑窗</option>
                <option value="never">直接上屏</option>
              </SelectField>
              <button
                type="button"
                onClick={addTitleSubRule}
                className="votype-press h-8 rounded-lg border border-slate-200/90 bg-white px-3 text-xs font-medium text-slate-700 hover:bg-slate-50"
              >
                添加子规则
              </button>
            </div>
          </div>

          {guardOpen ? (
            <PencilGuardBar
              message="分应用规则还有未保存的改动，确定放弃吗？"
              discardLabel="放弃修改"
              keepLabel="继续编辑"
              onDiscard={() => {
                setEditing(null);
                setGuardOpen(false);
              }}
              onKeepEditing={() => setGuardOpen(false)}
            />
          ) : (
            <div className="flex justify-end gap-2 pt-1">
              <button
                type="button"
                onClick={requestCancelEdit}
                className="votype-press h-8 rounded-lg border border-slate-200/90 bg-white px-3 text-xs text-slate-600"
              >
                取消
              </button>
              <button
                type="button"
                disabled={saving || !editing.name.trim() || editing.apps.length === 0}
                onClick={() => void handleSaveRule()}
                className="votype-press h-8 rounded-lg bg-[#2563EB] px-4 text-xs font-medium text-white hover:bg-[#1D4ED8] disabled:opacity-45"
              >
                {saving ? "保存中…" : "保存规则"}
              </button>
            </div>
          )}
        </section>
      )}

      {/* Existing Rules List */}
      <SettingsGroup
        title={`已配置规则（${settings.perAppRules.length}）`}
        description="按前台应用与窗口标题实时命中生效"
      >
        {settings.perAppRules.length === 0 ? (
          <div className="px-5 py-6 text-center text-xs text-slate-400">
            暂无分应用规则，点击右上角「新建应用规则」即可添加。
          </div>
        ) : (
          settings.perAppRules.map((rule) => (
            <div
              key={rule.id}
              className="flex flex-wrap items-center justify-between gap-3 px-5 py-3.5 transition-colors hover:bg-slate-50/70"
            >
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-2">
                  <span className="text-[13.5px] font-medium text-slate-900">
                    {rule.name}
                  </span>
                  {rule.titleRules && rule.titleRules.length > 0 && (
                    <span className="rounded bg-slate-100 px-1.5 py-0.5 text-[10.5px] text-slate-500">
                      {rule.titleRules.length} 条标题子规则
                    </span>
                  )}
                </div>
                <div className="mt-0.5 text-[12px] text-slate-500">
                  匹配应用：{rule.apps.join("、")}
                </div>
              </div>
              <div className="flex shrink-0 flex-wrap items-center gap-1.5 text-[11.5px]">
                <button
                  type="button"
                  onClick={() =>
                    updateRuleQuick(rule.id, {
                      reviewPolicy:
                        rule.reviewPolicy === "always" ? "never" : "always",
                    })
                  }
                  className={`votype-press h-7 rounded-lg border px-2.5 font-medium transition-colors ${
                    rule.reviewPolicy === "always"
                      ? "border-blue-200 bg-blue-50 text-[#2563EB]"
                      : "border-slate-200/90 bg-white text-slate-600 hover:bg-slate-50"
                  }`}
                >
                  {rule.reviewPolicy === "always" ? "弹出编辑窗" : "直接上屏"}
                </button>
                <button
                  type="button"
                  onClick={() =>
                    updateRuleQuick(rule.id, {
                      translateToEnglish: !rule.translateToEnglish,
                    })
                  }
                  className={`votype-press h-7 rounded-lg border px-2.5 font-medium transition-colors ${
                    rule.translateToEnglish
                      ? "border-emerald-200 bg-emerald-50 text-emerald-700"
                      : "border-slate-200/90 bg-white text-slate-500 hover:bg-slate-50"
                  }`}
                >
                  {rule.translateToEnglish ? "自动中译英" : "原语种"}
                </button>
                <button
                  type="button"
                  onClick={() => setEditing({ ...rule, titleRules: rule.titleRules ?? [] })}
                  className="votype-press h-7 rounded-lg border border-slate-200/90 bg-white px-2.5 font-medium text-slate-600 hover:bg-slate-50"
                >
                  编辑
                </button>
                <button
                  type="button"
                  onClick={() => void handleDeleteRule(rule.id)}
                  className="votype-press inline-flex h-7 w-7 items-center justify-center rounded-lg border border-slate-200/90 bg-white text-slate-400 hover:border-rose-200 hover:bg-rose-50 hover:text-rose-600"
                  title="删除规则"
                >
                  <Trash2 className="h-3.5 w-3.5" strokeWidth={1.85} />
                </button>
              </div>
            </div>
          ))
        )}
      </SettingsGroup>
    </div>
  );
}
