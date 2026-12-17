import { useEffect, useState } from "react";
import {
  ArrowUpCircle,
  BookUser,
  Check,
  Copy,
  FileSpreadsheet,
  KeyRound,
  Plus,
  Server,
  Shield,
  Smartphone,
  Trash2,
  X,
} from "lucide-react";
import { desktopApi } from "../../api";
import type {
  AppSettings,
  BootstrapState,
  GatewayStatus,
  HotwordRecord,
  LearningOverview,
  ProviderConfig,
  ProviderTestOutcome,
  RedactVocabPreview,
  RemoteRecordStatus,
  UpdateCheckOutcome,
} from "../../types";
import {
  ActionButton,
  PageHeader,
  SelectField,
  SettingRow,
  SettingsGroup,
  StatusBadge,
  ToggleSwitch,
} from "../ui/Primitives";

export function PromptsView({
  bootstrap,
  onPatchSettings,
}: {
  bootstrap: BootstrapState;
  onPatchSettings: (patch: Partial<AppSettings>) => void;
}) {
  const activeId = bootstrap.settings.activePromptId ?? "default_polish";

  return (
    <div className="space-y-5">
      <PageHeader
        title="润色提示词与技能"
        description="点击任意卡片即可设为默认润色提示词；分应用规则可单独覆盖指定软件的提示词。"
      />
      <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
        {bootstrap.settings.prompts.map((p) => {
          const isActive = activeId === p.id;
          return (
            <div
              key={p.id}
              className={`votype-card votype-card-interactive flex flex-col justify-between p-4 ${
                isActive
                  ? "bg-blue-50/25 shadow-[0_1px_3px_rgba(37,99,235,0.12),0_0_0_1.5px_rgba(37,99,235,0.52)]"
                  : ""
              }`}
            >
              <div>
                <div className="flex items-center justify-between gap-2">
                  <span className="text-[14px] font-semibold text-slate-900">
                    {p.name}
                  </span>
                  <span className="rounded-md bg-slate-100 px-2 py-0.5 text-[10.5px] font-medium text-slate-600">
                    {p.outputMode}
                  </span>
                </div>
                {p.description && (
                  <p className="mt-1 text-[12px] text-slate-500">
                    {p.description}
                  </p>
                )}
                <p className="mt-2.5 line-clamp-3 rounded-lg bg-slate-50/90 p-2.5 font-mono text-[11px] leading-relaxed text-slate-600">
                  {p.prompt}
                </p>
              </div>
              <div className="mt-3 flex items-center justify-between border-t border-slate-100 pt-2.5">
                <span className="font-mono text-[10.5px] text-slate-400">
                  {p.id}
                </span>
                <button
                  type="button"
                  onClick={() => onPatchSettings({ activePromptId: p.id })}
                  className={`votype-press inline-flex h-7 items-center gap-1 rounded-lg px-2.5 text-[11.5px] font-medium ${
                    isActive
                      ? "bg-[#2563EB] text-white"
                      : "border border-slate-200/90 bg-white text-slate-700 hover:bg-slate-50"
                  }`}
                >
                  {isActive && <Check className="h-3 w-3" strokeWidth={2.2} />}
                  {isActive ? "当前默认" : "设为默认"}
                </button>
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}

interface CandidateHotword {
  target: string;
  originals: string[];
  category: string;
  duplicate: boolean;
  selected: boolean;
}

function parseBatchHotwordText(
  raw: string,
  existingTargets: Set<string>
): CandidateHotword[] {
  const seen = new Set<string>();
  const rows: CandidateHotword[] = [];
  for (const line of raw.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;
    const parts = trimmed
      .split(/[,\t，]+/)
      .map((s) => s.trim())
      .filter(Boolean);
    if (parts.length === 0) continue;
    // Ignore header row like "target,originals" or "错词,目标词"
    if (
      rows.length === 0 &&
      parts.length >= 2 &&
      /^(word|term|target|original|错词|原词|目标词|热词)$/i.test(parts[0])
    ) {
      continue;
    }
    const target = parts.length >= 2 ? parts[1] : parts[0];
    const originals = parts.length >= 2 ? [parts[0]] : [];
    if (target.length < 2 || target.length > 48) continue;
    const key = target.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    const duplicate = existingTargets.has(key);
    rows.push({
      target,
      originals,
      category: originals.length > 0 ? "csv_correction" : "csv_import",
      duplicate,
      selected: !duplicate,
    });
  }
  return rows;
}

export function VocabularyView({
  hotwords,
  learning,
  onConfirmProfile,
  onRefreshHotwords,
  seedWordText = null,
  onConsumedSeed,
  onNotify,
}: {
  hotwords: HotwordRecord[];
  learning: LearningOverview;
  onConfirmProfile: (scope: string) => void;
  onRefreshHotwords: () => Promise<void>;
  seedWordText?: string | null;
  onConsumedSeed?: () => void;
  onNotify?: (message: string) => void;
}) {
  const [sampleInput, setSampleInput] = useState(
    "OpenAI sk-proj-TestDummy1234567890abcdef Phone 13812345678 v0.1.0 Kubernetes 《架构评审纪要》"
  );
  const [preview, setPreview] = useState<RedactVocabPreview | null>(null);
  const [importMode, setImportMode] = useState<"closed" | "contacts" | "csv">("closed");
  const [csvDraft, setCsvDraft] = useState("");
  const [quickTarget, setQuickTarget] = useState("");
  const [quickWrong, setQuickWrong] = useState("");
  const [quickAdding, setQuickAdding] = useState(false);
  const [candidates, setCandidates] = useState<CandidateHotword[]>([]);
  const [importBusy, setImportBusy] = useState(false);
  const [importStatus, setImportStatus] = useState<string | null>(null);

  useEffect(() => {
    if (!seedWordText) return;
    setQuickTarget(seedWordText.trim().slice(0, 40));
    onConsumedSeed?.();
  }, [seedWordText]);

  const handleQuickAddHotword = async () => {
    const target = quickTarget.trim();
    if (!target || quickAdding) return;
    setQuickAdding(true);
    try {
      const wrong = quickWrong.trim();
      await desktopApi.batchUpsertHotwords([
        {
          target,
          originals: wrong ? [wrong] : [],
          category: "custom",
          forceReplace: Boolean(wrong),
        },
      ]);
      await onRefreshHotwords();
      setQuickTarget("");
      setQuickWrong("");
      onNotify?.(`已收录个人热词「${target}」`);
    } finally {
      setQuickAdding(false);
    }
  };

  const existingTargetSet = new Set(hotwords.map((h) => h.target.trim().toLowerCase()));

  const runPreview = async () => {
    setPreview(
      await desktopApi.previewRedaction(
        "Cursor",
        "Votype - Cursor",
        "",
        sampleInput
      )
    );
  };

  const handleLoadContacts = async () => {
    setImportMode("contacts");
    setImportBusy(true);
    setImportStatus(null);
    setCandidates([]);
    try {
      const res = await desktopApi.fetchMacosContactNames();
      if (!res.ok) {
        setImportStatus(res.error ?? "未能读取通讯录联系人");
        return;
      }
      const mapped: CandidateHotword[] = res.names.map((name) => {
        const dup = existingTargetSet.has(name.trim().toLowerCase());
        return {
          target: name,
          originals: [],
          category: "contact_name",
          duplicate: dup,
          selected: !dup,
        };
      });
      setCandidates(mapped);
      if (mapped.length === 0) {
        setImportStatus("通讯录中未发现可导入的有效人名。");
      }
    } finally {
      setImportBusy(false);
    }
  };

  const handleParseCsv = (text: string) => {
    setCsvDraft(text);
    setImportStatus(null);
    setCandidates(parseBatchHotwordText(text, existingTargetSet));
  };

  const handleCsvFileChange = async (file: File | null) => {
    if (!file) return;
    const text = await file.text();
    handleParseCsv(text);
  };

  const handleConfirmBatchImport = async () => {
    const picked = candidates.filter((c) => c.selected);
    if (picked.length === 0) return;
    setImportBusy(true);
    setImportStatus(null);
    try {
      const res = await desktopApi.batchUpsertHotwords(
        picked.map((p) => ({
          target: p.target,
          originals: p.originals,
          category: p.category,
          forceReplace: p.originals.length > 0,
        }))
      );
      await onRefreshHotwords();
      setImportStatus(`已成功导入 ${res.imported} 个热词（跳过 ${res.skipped} 项）`);
      setCandidates([]);
      setCsvDraft("");
      setImportMode("closed");
    } catch (err) {
      setImportStatus(`导入失败：${err instanceof Error ? err.message : String(err)}`);
    } finally {
      setImportBusy(false);
    }
  };

  const selectedCount = candidates.filter((c) => c.selected).length;

  return (
    <div className="space-y-5">
      <PageHeader
        title="热词词库、改错学习与隐私自测"
        description="已自动在识别与润色前后生效你的个人热词与纠错规则；画像草稿经确认后自动注入润色上下文。"
      />

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <SettingsGroup title="分应用偏好画像（PreferenceProfile）">
          <div className="space-y-3 p-4">
            {learning.profiles.length === 0 ? (
              <p className="text-xs text-slate-500">
                暂无待确认画像草稿；累计上屏或弹窗改错样本达标后自动合成。
              </p>
            ) : (
              learning.profiles.map((prof) => (
                <div
                  key={prof.id}
                  className="rounded-xl bg-slate-50 p-3.5 text-xs ring-1 ring-slate-200/70"
                >
                  <div className="flex items-center justify-between">
                    <span className="font-semibold text-slate-900">
                      {prof.appScope}
                    </span>
                    <span
                      className={`rounded-full px-2 py-0.5 text-[10.5px] font-medium ${
                        prof.status === "active"
                          ? "bg-emerald-50 text-emerald-700"
                          : "bg-amber-50 text-amber-800"
                      }`}
                    >
                      {prof.status === "active" ? "已激活" : "待确认草稿"}
                    </span>
                  </div>
                  <p className="mt-1.5 leading-relaxed text-slate-700">
                    {prof.summaryText}
                  </p>
                  {prof.status !== "active" && (
                    <button
                      type="button"
                      onClick={() => onConfirmProfile(prof.appScope)}
                      className="votype-press mt-2.5 inline-flex items-center gap-1 rounded-lg bg-slate-900 px-3 py-1 text-[11px] font-medium text-white hover:bg-slate-800"
                    >
                      <Check className="h-3 w-3" />
                      确认启用
                    </button>
                  )}
                </div>
              ))
            )}

            <div className="pt-2">
              {/* Quick single-word / correction add bar (also pre-filled from history "选词加入词典") */}
              <div className="mb-3 flex flex-wrap items-center gap-1.5 rounded-xl border border-slate-200/80 bg-slate-50/70 p-2">
                <input
                  type="text"
                  aria-label="新增个人热词"
                  value={quickTarget}
                  onChange={(e) => setQuickTarget(e.target.value)}
                  placeholder="正确写法（如 Kubernetes / 专有名词）"
                  className="h-7 min-w-[140px] flex-1 rounded-lg border border-slate-200/90 bg-white px-2.5 text-xs text-slate-800"
                />
                <input
                  type="text"
                  aria-label="常见误识原文"
                  value={quickWrong}
                  onChange={(e) => setQuickWrong(e.target.value)}
                  placeholder="曾被听成（可选）"
                  className="h-7 w-[125px] rounded-lg border border-slate-200/90 bg-white px-2.5 text-xs text-slate-800"
                />
                <button
                  type="button"
                  disabled={quickAdding || !quickTarget.trim()}
                  onClick={() => void handleQuickAddHotword()}
                  className="votype-press h-7 rounded-lg bg-[#235DE2] px-2.5 text-[11.5px] font-medium text-white hover:bg-[#1B4BC0] disabled:opacity-45"
                >
                  加入词典
                </button>
              </div>

              <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
                <span className="text-xs font-semibold text-slate-700">
                  已收录热词（{hotwords.length}）
                </span>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    disabled={importBusy}
                    onClick={() => void handleLoadContacts()}
                    className="votype-press inline-flex h-7 items-center gap-1 rounded-lg border border-slate-200/90 bg-white px-2.5 text-[11px] font-medium text-slate-700 hover:bg-slate-50 disabled:opacity-50"
                  >
                    <BookUser className="h-3 w-3 text-[#2563EB]" />
                    通讯录人名导入
                  </button>
                  <button
                    type="button"
                    disabled={importBusy}
                    onClick={() => {
                      setImportMode(importMode === "csv" ? "closed" : "csv");
                      setImportStatus(null);
                      setCandidates(parseBatchHotwordText(csvDraft, existingTargetSet));
                    }}
                    className="votype-press inline-flex h-7 items-center gap-1 rounded-lg border border-slate-200/90 bg-white px-2.5 text-[11px] font-medium text-slate-700 hover:bg-slate-50 disabled:opacity-50"
                  >
                    <FileSpreadsheet className="h-3 w-3 text-emerald-600" />
                    CSV / 文本批量导入
                  </button>
                </div>
              </div>

              {importStatus && (
                <div className="mb-2 rounded-lg border border-blue-200/80 bg-blue-50/70 px-2.5 py-1.5 text-[11px] text-blue-800">
                  {importStatus}
                </div>
              )}

              {importMode !== "closed" && (
                <div className="mb-3 space-y-2.5 rounded-xl border border-slate-200/90 bg-slate-50/75 p-3">
                  <div className="flex items-center justify-between">
                    <span className="text-[11.5px] font-semibold text-slate-800">
                      {importMode === "contacts"
                        ? "通讯录人名导入预览（仅本地读取姓名，不上传云端）"
                        : "CSV / 文本批量导入预览（支持每行一词，或 错词,目标词 两列）"}
                    </span>
                    <button
                      type="button"
                      onClick={() => {
                        setImportMode("closed");
                        setCandidates([]);
                      }}
                      className="rounded p-0.5 text-slate-400 hover:bg-slate-200/60 hover:text-slate-600"
                      aria-label="关闭导入预览"
                    >
                      <X className="h-3.5 w-3.5" />
                    </button>
                  </div>

                  {importMode === "csv" && (
                    <div className="space-y-2">
                      <div className="flex items-center gap-2">
                        <label className="votype-press inline-flex h-7 cursor-pointer items-center gap-1 rounded-lg border border-slate-200 bg-white px-2.5 text-[11px] font-medium text-slate-700 hover:bg-slate-50">
                          选择 .csv / .txt 文件
                          <input
                            type="file"
                            accept=".csv,.txt,text/csv,text/plain"
                            className="hidden"
                            onChange={(e) =>
                              void handleCsvFileChange(e.target.files?.[0] ?? null)
                            }
                          />
                        </label>
                        <span className="text-[11px] text-slate-500">
                          或直接粘贴词表至下方文本框
                        </span>
                      </div>
                      <textarea
                        value={csvDraft}
                        onChange={(e) => handleParseCsv(e.target.value)}
                        rows={3}
                        placeholder={"例如：\nKubernetes\n安提格拉维蒂,Antigravity\n沃泰普,Votype"}
                        className="w-full rounded-lg border border-slate-200/90 bg-white p-2 font-mono text-[11px] text-slate-800"
                      />
                    </div>
                  )}

                  {importBusy ? (
                    <p className="text-[11px] text-slate-500">正在读取与解析候选词…</p>
                  ) : candidates.length > 0 ? (
                    <div className="space-y-2">
                      <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-slate-600">
                        <span>
                          共解析 {candidates.length} 项 · 已选 {selectedCount} 项
                        </span>
                        <div className="flex items-center gap-2">
                          <button
                            type="button"
                            onClick={() =>
                              setCandidates((prev) =>
                                prev.map((c) => ({ ...c, selected: !c.duplicate }))
                              )
                            }
                            className="text-[#2563EB] hover:underline"
                          >
                            仅选新词
                          </button>
                          <button
                            type="button"
                            onClick={() =>
                              setCandidates((prev) =>
                                prev.map((c) => ({ ...c, selected: true }))
                              )
                            }
                            className="text-slate-600 hover:underline"
                          >
                            全选
                          </button>
                          <button
                            type="button"
                            onClick={() =>
                              setCandidates((prev) =>
                                prev.map((c) => ({ ...c, selected: false }))
                              )
                            }
                            className="text-slate-500 hover:underline"
                          >
                            清空
                          </button>
                        </div>
                      </div>
                      <div className="flex max-h-36 flex-wrap gap-1.5 overflow-y-auto rounded-lg border border-slate-200/80 bg-white p-2">
                        {candidates.map((cand, idx) => (
                          <button
                            key={`${cand.target}-${idx}`}
                            type="button"
                            onClick={() =>
                              setCandidates((prev) =>
                                prev.map((item, i) =>
                                  i === idx ? { ...item, selected: !item.selected } : item
                                )
                              )
                            }
                            className={`inline-flex items-center gap-1 rounded-md px-2 py-0.5 text-[11px] transition-colors ${
                              cand.selected
                                ? "bg-blue-50 font-medium text-[#2563EB] ring-1 ring-blue-300"
                                : "bg-slate-100 text-slate-500 line-through"
                            }`}
                          >
                            <span>
                              {cand.originals.length > 0
                                ? `${cand.originals[0]} → ${cand.target}`
                                : cand.target}
                            </span>
                            {cand.duplicate && (
                              <span className="rounded bg-slate-200/80 px-1 text-[9.5px] text-slate-600 no-underline">
                                已有
                              </span>
                            )}
                          </button>
                        ))}
                      </div>
                      <div className="flex justify-end">
                        <button
                          type="button"
                          disabled={selectedCount === 0 || importBusy}
                          onClick={() => void handleConfirmBatchImport()}
                          className="votype-press inline-flex h-7 items-center gap-1 rounded-lg bg-[#2563EB] px-3 text-[11.5px] font-medium text-white hover:bg-[#1D4ED8] disabled:opacity-50"
                        >
                          <Check className="h-3 w-3" />
                          确认导入 {selectedCount} 个热词
                        </button>
                      </div>
                    </div>
                  ) : null}
                </div>
              )}

              <div className="flex flex-wrap gap-1.5">
                {hotwords.slice(0, 48).map((hw) => (
                  <span
                    key={hw.id}
                    className="rounded-md bg-slate-100 px-2 py-0.5 text-[11px] font-medium text-slate-700"
                  >
                    {hw.target}
                  </span>
                ))}
              </div>
            </div>
          </div>
        </SettingsGroup>

        <SettingsGroup title="本地隐私脱敏 & 屏幕动态热词验证">
          <div className="space-y-3 p-4 text-xs">
            <textarea
              value={sampleInput}
              onChange={(e) => setSampleInput(e.target.value)}
              rows={3}
              className="w-full rounded-xl border border-slate-200/90 bg-white p-2.5 text-xs text-slate-800 transition-colors"
            />
            <button
              type="button"
              onClick={runPreview}
              className="votype-press inline-flex h-8 items-center gap-1.5 rounded-lg bg-[#2563EB] px-3.5 text-xs font-medium text-white hover:bg-[#1D4ED8]"
            >
              <Shield className="h-3.5 w-3.5" />
              运行本地脱敏与热词提取
            </button>
            {preview && (
              <div className="space-y-2 rounded-xl bg-slate-50 p-3 ring-1 ring-slate-200/70">
                <div className="font-mono text-[11px] leading-relaxed text-slate-800">
                  {preview.redactedText}
                </div>
                <div className="flex flex-wrap gap-1">
                  {preview.screenVocab.allTerms.map((t) => (
                    <span
                      key={t}
                      className="rounded-md bg-blue-50 px-2 py-0.5 text-[11px] font-medium text-[#2563EB]"
                    >
                      {t}
                    </span>
                  ))}
                </div>
              </div>
            )}
          </div>
        </SettingsGroup>
      </div>
    </div>
  );
}

export function SystemView({
  bootstrap,
  onPatchSettings,
  onRefreshAll,
}: {
  bootstrap: BootstrapState;
  onPatchSettings: (patch: Partial<AppSettings>) => void;
  onRefreshAll: () => void;
}) {
  const [gwStatus, setGwStatus] = useState<GatewayStatus>(bootstrap.gatewayStatus);
  const [localKeyInput, setLocalKeyInput] = useState("");
  const [copiedUrl, setCopiedUrl] = useState(false);
  const [provId, setProvId] = useState("");
  const [provLabel, setProvLabel] = useState("");
  const [provUrl, setProvUrl] = useState("https://api.openai.com/v1");
  const [provFormat, setProvFormat] = useState<"open_ai" | "anthropic">("open_ai");
  const [provKey, setProvKey] = useState("");
  const [testResults, setTestResults] = useState<Record<string, ProviderTestOutcome>>({});
  const [savingProv, setSavingProv] = useState(false);
  const [remoteStatus, setRemoteStatus] = useState<RemoteRecordStatus | null>(null);
  const [copiedRemote, setCopiedRemote] = useState(false);
  const [updateOutcome, setUpdateOutcome] = useState<UpdateCheckOutcome | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);

  useEffect(() => {
    setGwStatus(bootstrap.gatewayStatus);
  }, [bootstrap.gatewayStatus]);

  useEffect(() => {
    void desktopApi.getRemoteRecordStatus().then(setRemoteStatus);
  }, [bootstrap.settings.remoteRecordEnabled, bootstrap.settings.remoteRecordPort]);

  const handleCopyRemoteUrl = () => {
    if (!remoteStatus?.lanUrl) return;
    navigator.clipboard?.writeText(remoteStatus.lanUrl).catch(() => {});
    setCopiedRemote(true);
    setTimeout(() => setCopiedRemote(false), 1200);
  };

  const handleCheckUpdate = async () => {
    setCheckingUpdate(true);
    try {
      const res = await desktopApi.checkAppUpdate();
      setUpdateOutcome(res);
    } finally {
      setCheckingUpdate(false);
    }
  };

  const handleSaveLocalKey = async () => {
    if (!localKeyInput.trim()) return;
    const st = await desktopApi.updateLocalApiKey(localKeyInput.trim());
    setGwStatus(st);
    setLocalKeyInput("");
    onRefreshAll();
  };

  const handleCopyGatewayUrl = () => {
    if (!gwStatus.bindUrl) return;
    navigator.clipboard?.writeText(gwStatus.bindUrl).catch(() => {});
    setCopiedUrl(true);
    setTimeout(() => setCopiedUrl(false), 1200);
  };

  const handleAddProvider = async () => {
    const cleanId = provId.trim().toLowerCase().replace(/[^a-z0-9_-]/g, "");
    if (!cleanId || !provUrl.trim()) return;
    setSavingProv(true);
    try {
      const cfg: ProviderConfig = {
        id: cleanId,
        label: provLabel.trim() || cleanId,
        baseUrl: provUrl.trim(),
        apiFormat: provFormat,
        modelsEndpoint: "/models",
        supportsStructuredOutput: true,
        customHeaders: {},
      };
      await desktopApi.upsertProvider(cfg, provKey.trim() || undefined);
      setProvId("");
      setProvLabel("");
      setProvKey("");
      onRefreshAll();
    } finally {
      setSavingProv(false);
    }
  };

  const handleTestProvider = async (id: string) => {
    const res = await desktopApi.testProvider(id);
    setTestResults((prev) => ({ ...prev, [id]: res }));
  };

  const handleDeleteProvider = async (id: string) => {
    await desktopApi.deleteProvider(id);
    onRefreshAll();
  };

  return (
    <div className="space-y-5">
      <PageHeader
        title="服务商密钥、本地网关与系统诊断"
        description="可视化管理云端模型服务商与密钥（永不明文回显），并实时启停本地 OpenAI 兼容网关。"
      />

      <SettingsGroup
        title="在线服务商与 API 密钥管理"
        description="保存后自动平级挂载进统一模型池（润色 LLM 与在线语音 ASR）"
      >
        <div className="divide-y divide-slate-100">
          {bootstrap.settings.providers.map((p) => {
            const hasKey = Boolean(
              bootstrap.settings.apiKeys[p.id]?.some((k) => k.enabled && k.key)
            );
            const tr = testResults[p.id];
            return (
              <div
                key={p.id}
                className="flex flex-wrap items-center justify-between gap-3 px-5 py-3.5 text-xs transition-colors hover:bg-slate-50/60"
              >
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <span
                      className={`h-2 w-2 rounded-full ${
                        hasKey ? "bg-emerald-500" : "bg-amber-400"
                      }`}
                    />
                    <span className="text-[13px] font-semibold text-slate-900">
                      {p.label}
                    </span>
                    <span className="rounded bg-slate-100 px-1.5 py-0.5 font-mono text-[10.5px] text-slate-500">
                      {p.id}
                    </span>
                    <span className="text-[11px] text-slate-500">
                      {hasKey ? "密钥已安全保存" : "未填密钥"}
                    </span>
                  </div>
                  <div className="mt-0.5 truncate pl-4 font-mono text-[11px] text-slate-400">
                    {p.baseUrl}
                  </div>
                  {tr && (
                    <div
                      className={`mt-1 pl-4 text-[11px] font-medium ${
                        tr.ok ? "text-emerald-700" : "text-rose-600"
                      }`}
                    >
                      {tr.message}（{tr.latencyMs} ms）
                    </div>
                  )}
                </div>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => void handleTestProvider(p.id)}
                    className="votype-press h-7 rounded-lg border border-slate-200/90 bg-white px-2.5 text-[11.5px] font-medium text-slate-700 hover:bg-slate-50"
                  >
                    测连通
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleDeleteProvider(p.id)}
                    className="votype-press flex h-7 w-7 items-center justify-center rounded-lg border border-slate-200/90 bg-white text-slate-400 hover:border-rose-200 hover:bg-rose-50 hover:text-rose-600"
                    title="删除服务商"
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>
            );
          })}

          <div className="space-y-2.5 bg-slate-50/70 p-4 text-xs">
            <div className="flex items-center gap-1.5 font-semibold text-slate-700">
              <KeyRound className="h-3.5 w-3.5 text-[#2563EB]" />
              新增 / 更新服务商与密钥
            </div>
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-4">
              <input
                type="text"
                value={provId}
                onChange={(e) => setProvId(e.target.value)}
                placeholder="标识 ID（如 deepseek）"
                className="h-8 rounded-lg border border-slate-200/90 bg-white px-2.5 text-xs transition-colors"
              />
              <input
                type="text"
                value={provLabel}
                onChange={(e) => setProvLabel(e.target.value)}
                placeholder="显示名称（如 DeepSeek）"
                className="h-8 rounded-lg border border-slate-200/90 bg-white px-2.5 text-xs transition-colors"
              />
              <input
                type="text"
                value={provUrl}
                onChange={(e) => setProvUrl(e.target.value)}
                placeholder="Base URL（含 /v1）"
                className="h-8 rounded-lg border border-slate-200/90 bg-white px-2.5 text-xs transition-colors sm:col-span-2"
              />
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <SelectField
                aria-label="接口格式"
                value={provFormat}
                onChange={(e) =>
                  setProvFormat(e.target.value as "open_ai" | "anthropic")
                }
                className="w-[155px]"
              >
                <option value="open_ai">OpenAI 兼容格式</option>
                <option value="anthropic">Anthropic 格式</option>
              </SelectField>
              <input
                type="password"
                value={provKey}
                onChange={(e) => setProvKey(e.target.value)}
                placeholder="输入 API Key（安全落盘，界面脱敏不回显）"
                className="h-8 min-w-[220px] flex-1 rounded-lg border border-slate-200/90 bg-white px-2.5 text-xs transition-colors"
              />
              <button
                type="button"
                disabled={savingProv || !provId.trim()}
                onClick={() => void handleAddProvider()}
                className="votype-press inline-flex h-8 items-center gap-1 rounded-lg bg-[#2563EB] px-3.5 text-xs font-medium text-white hover:bg-[#1D4ED8] disabled:opacity-50"
              >
                <Plus className="h-3.5 w-3.5" />
                保存服务商
              </button>
            </div>
          </div>
        </div>
      </SettingsGroup>

      <SettingsGroup
        title="OpenAI 兼容本地网关（实时启停）"
        actions={
          <div className="flex items-center gap-1.5">
            <StatusBadge tone={gwStatus.running ? "success" : "neutral"} dot>
              {gwStatus.running ? gwStatus.bindUrl : "已停止"}
            </StatusBadge>
            {gwStatus.running && gwStatus.bindUrl && (
              <ActionButton size="sm" onClick={handleCopyGatewayUrl}>
                {copiedUrl ? (
                  <Check className="h-3 w-3 text-emerald-600" />
                ) : (
                  <Copy className="h-3 w-3" />
                )}
                {copiedUrl ? "已复制" : "复制地址"}
              </ActionButton>
            )}
          </div>
        }
      >
        <SettingRow
          icon={Server}
          title="启用本地 API 网关"
          description={
            gwStatus.error
              ? gwStatus.error
              : "提供 /v1/models、/v1/chat/completions 与 /v1/audio/transcriptions，需常时 SHA256 鉴权"
          }
        >
          <ToggleSwitch
            checked={bootstrap.settings.openaiApi.enabled}
            onChange={(enabled) =>
              onPatchSettings({
                openaiApi: { ...bootstrap.settings.openaiApi, enabled },
              })
            }
            ariaLabel="启用本地网关"
          />
        </SettingRow>
        <SettingRow
          title="监听端口与访问密钥"
          description="设置访问密钥后，开启上方开关即可立即绑定本地端口"
        >
          <div className="flex flex-wrap items-center gap-2">
            <input
              type="number"
              value={bootstrap.settings.openaiApi.port}
              onChange={(e) =>
                onPatchSettings({
                  openaiApi: {
                    ...bootstrap.settings.openaiApi,
                    port: Number(e.target.value) || 33178,
                  },
                })
              }
              className="h-8 w-24 rounded-lg border border-slate-200/90 bg-white px-2.5 text-xs tabular-nums transition-colors"
            />
            <input
              type="password"
              value={localKeyInput}
              onChange={(e) => setLocalKeyInput(e.target.value)}
              placeholder={
                bootstrap.settings.openaiApi.accessKey
                  ? "已配置（输入新密钥可覆盖）"
                  : "设置本地网关 Access Key"
              }
              className="h-8 w-48 rounded-lg border border-slate-200/90 bg-white px-2.5 text-xs transition-colors"
            />
            <button
              type="button"
              disabled={!localKeyInput.trim()}
              onClick={() => void handleSaveLocalKey()}
              className="votype-press h-8 rounded-lg border border-slate-200/90 bg-white px-3 text-xs font-medium text-slate-700 hover:bg-slate-50 disabled:opacity-40"
            >
              更新密钥
            </button>
          </div>
        </SettingRow>
      </SettingsGroup>

      <SettingsGroup
        title="手机局域网远程语音录入"
        description="同 Wi-Fi 下手机浏览器打开下方地址即可当无线麦克风使用，识别后直接插入 Mac 当前光标处"
        actions={
          remoteStatus?.running && remoteStatus.lanUrl ? (
            <div className="flex items-center gap-1.5">
              <StatusBadge tone="success" dot>
                {remoteStatus.lanUrl}
              </StatusBadge>
              <ActionButton size="sm" onClick={handleCopyRemoteUrl}>
                {copiedRemote ? (
                  <Check className="h-3 w-3 text-emerald-600" />
                ) : (
                  <Copy className="h-3 w-3" />
                )}
                {copiedRemote ? "已复制" : "复制"}
              </ActionButton>
            </div>
          ) : (
            <StatusBadge tone="neutral">未启动</StatusBadge>
          )
        }
      >
        <SettingRow
          icon={Smartphone}
          title="开启局域网手机麦克风服务"
          description={
            remoteStatus?.error
              ? remoteStatus.error
              : "仅监听本地局域网，手机无需安装 App，支持录音直传与智能润色"
          }
        >
          <div className="flex items-center gap-2">
            <input
              type="number"
              aria-label="远程录入端口"
              value={bootstrap.settings.remoteRecordPort ?? 33180}
              onChange={(e) =>
                onPatchSettings({
                  remoteRecordPort: Number(e.target.value) || 33180,
                })
              }
              className="h-8 w-24 rounded-lg border border-slate-200/90 bg-white px-2.5 text-xs tabular-nums"
            />
            <ToggleSwitch
              checked={bootstrap.settings.remoteRecordEnabled}
              onChange={(v) => onPatchSettings({ remoteRecordEnabled: v })}
              ariaLabel="开启手机局域网远程录入"
            />
          </div>
        </SettingRow>
      </SettingsGroup>

      <SettingsGroup title="应用更新与侧车诊断">
        <SettingRow
          icon={ArrowUpCircle}
          title={`当前版本 v${bootstrap.version}`}
          description={
            updateOutcome
              ? updateOutcome.message
              : "检查 Votype 最新版本发布说明与安装包"
          }
        >
          <button
            type="button"
            disabled={checkingUpdate}
            onClick={() => void handleCheckUpdate()}
            className="votype-press h-8 rounded-lg border border-slate-200/90 bg-white px-3 text-xs font-medium text-slate-700 hover:bg-slate-50 disabled:opacity-50"
          >
            {checkingUpdate ? "检查中…" : "检查更新"}
          </button>
        </SettingRow>
        <SettingRow
          title="数据目录"
          description="当前应用数据目录（v2 使用独立 votype.db 与 settings.json，自动兼容旧版数据与模型）"
        >
          <code className="max-w-xs truncate rounded-lg bg-slate-100 px-2.5 py-1 text-[11px] text-slate-700">
            {bootstrap.dataDir}
          </code>
        </SettingRow>
        <SettingRow
          title="隔离侧车与辅助器"
          description="votype-llm（Metal + 4-gram 推测解码）、votype-asr（Metal 流式增量）、VotypeAppleSpeech、VotypeVisionOcr"
        >
          <span className="rounded-full bg-emerald-50 px-2.5 py-1 text-[11.5px] font-medium text-emerald-700">
            4 项组件已内嵌 Contents/Helpers
          </span>
        </SettingRow>
      </SettingsGroup>
    </div>
  );
}
