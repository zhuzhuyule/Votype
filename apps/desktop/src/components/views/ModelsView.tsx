import { useEffect, useState } from "react";
import {
  Check,
  CheckCircle2,
  Cpu,
  Download,
  Globe,
  HardDrive,
  Loader2,
  Plus,
  Search,
  Sparkles,
  Trash2,
  Zap,
} from "lucide-react";
import { desktopApi } from "../../api";
import type {
  AppSettings,
  BootstrapState,
  CustomModelInput,
  HardwareRecommendation,
  ModelDownloadEvent,
  ModelRole,
} from "../../types";
import {
  ActionButton,
  CalloutBanner,
  PageHeader,
  SegmentedControl,
  SelectField,
  SettingRow,
  SettingsGroup,
  StatusBadge,
  ToggleSwitch,
} from "../ui/Primitives";

interface Props {
  bootstrap: BootstrapState;
  onPatchSettings: (patch: Partial<AppSettings>) => void;
  onRefreshAll: () => void;
}

function formatSize(bytes: number): string {
  if (bytes <= 0) return "系统内置 / 在线";
  if (bytes >= 1e9) return `${(bytes / 1e9).toFixed(2)} GB`;
  if (bytes >= 1e6) return `${(bytes / 1e6).toFixed(0)} MB`;
  return `${(bytes / 1e3).toFixed(0)} KB`;
}

export function ModelsView({ bootstrap, onPatchSettings, onRefreshAll }: Props) {
  const [roleTab, setRoleTab] = useState<ModelRole>("llm");
  const [mirror, setMirror] = useState<"china" | "global">("china");
  const [modelQuery, setModelQuery] = useState("");
  const [installFilter, setInstallFilter] = useState<"all" | "installed" | "available">("all");
  const [downloads, setDownloads] = useState<Record<string, ModelDownloadEvent>>({});
  const [hwRec, setHwRec] = useState<HardwareRecommendation | null>(null);
  const [showAddCustom, setShowAddCustom] = useState(false);
  const [customForm, setCustomForm] = useState<CustomModelInput>({
    id: "",
    displayName: "",
    role: "llm",
    runtime: "local_llm_gguf",
    providerId: "local_llm",
    localPath: "",
    description: "",
  });
  const { settings, models } = bootstrap;
  const roleModels = models.filter((m) => m.descriptor.role === roleTab);
  const activeEntry =
    roleModels.find((m) =>
      roleTab === "asr"
        ? m.descriptor.id === settings.activeAsrModelId
        : m.descriptor.id === settings.activeLlmModelId
    ) ?? roleModels[0];
  const filtered = roleModels.filter((m) => {
    if (installFilter === "installed" && !m.installed) return false;
    if (installFilter === "available" && m.installed) return false;
    const q = modelQuery.trim().toLowerCase();
    if (!q) return true;
    return (
      m.descriptor.displayName.toLowerCase().includes(q) ||
      m.descriptor.id.toLowerCase().includes(q) ||
      m.descriptor.description.toLowerCase().includes(q)
    );
  });
  const totalInstalledLocalBytes = models
    .filter((m) => m.installed && m.descriptor.artifact?.sizeBytes)
    .reduce((sum, m) => sum + (m.descriptor.artifact?.sizeBytes ?? 0), 0);
  const llmModels = models.filter((m) => m.descriptor.role === "llm");
  const customIds = new Set((settings.customModels ?? []).map((m) => m.id));

  useEffect(() => {
    void desktopApi.getHardwareRecommendation().then(setHwRec);
  }, []);

  const handleSaveCustomModel = async () => {
    if (!customForm.id.trim() || !customForm.displayName.trim()) return;
    await desktopApi.upsertCustomModel(customForm);
    setShowAddCustom(false);
    setCustomForm({
      id: "",
      displayName: "",
      role: "llm",
      runtime: "local_llm_gguf",
      providerId: "local_llm",
      localPath: "",
      description: "",
    });
    onRefreshAll();
  };

  const handleDeleteCustomModel = async (id: string) => {
    await desktopApi.deleteCustomModel(id);
    onRefreshAll();
  };

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    void desktopApi
      .listenModelDownload((ev) => {
        setDownloads((prev) => ({ ...prev, [ev.modelId]: ev }));
        if (ev.status === "completed") {
          onRefreshAll();
        }
      })
      .then((fn) => {
        unlisten = fn;
      });
    return () => {
      unlisten?.();
    };
  }, [onRefreshAll]);

  const handleDownload = async (modelId: string) => {
    setDownloads((prev) => ({
      ...prev,
      [modelId]: {
        modelId,
        downloadedBytes: 0,
        totalBytes: null,
        percent: 0,
        resumed: false,
        status: "downloading",
        message: "正在连接下载源…",
      },
    }));
    try {
      await desktopApi.downloadModel(modelId, mirror);
      onRefreshAll();
    } catch (e) {
      setDownloads((prev) => ({
        ...prev,
        [modelId]: {
          modelId,
          downloadedBytes: 0,
          totalBytes: null,
          percent: 0,
          resumed: false,
          status: "error",
          message: String(e),
        },
      }));
    }
  };

  return (
    <div className="space-y-5">
      <PageHeader
        title="统一模型池（ModelRegistry）"
        description="本地金属模型、Apple Speech 与在线服务商平级调度，自动复用旧版权重目录并支持断点续传。"
        actions={
          <>
            <SegmentedControl
              ariaLabel="下载镜像源"
              value={mirror}
              onChange={setMirror}
              options={[
                {
                  value: "china",
                  label: "国内镜像",
                  icon: <Globe className="h-3.5 w-3.5 text-slate-400" strokeWidth={1.85} />,
                },
                { value: "global", label: "国际直连" },
              ]}
            />

            <SegmentedControl
              asTabs
              ariaLabel="模型池分类"
              value={roleTab}
              onChange={setRoleTab}
              options={[
                {
                  value: "llm",
                  label: "润色与改写（LLM）",
                  icon: <Sparkles className="h-3.5 w-3.5 text-[#2563EB]" strokeWidth={1.85} />,
                },
                {
                  value: "asr",
                  label: "语音识别（ASR）",
                  icon: <Cpu className="h-3.5 w-3.5 text-emerald-600" strokeWidth={1.85} />,
                },
              ]}
            />

            <ActionButton onClick={() => setShowAddCustom((v) => !v)}>
              <Plus className="h-3.5 w-3.5 text-[#2563EB]" strokeWidth={2.2} />
              添加自定义模型
            </ActionButton>
          </>
        }
      />

      {/* Featured Active Model Spotlight Card (from Votype reference design) */}
      {activeEntry && (
        <section className="relative overflow-hidden rounded-[16px] border border-[#D4E1FF] bg-gradient-to-r from-[#F5F8FF] via-[#EFF5FF] to-[#E8F1FF] p-5">
          <div className="relative z-10 flex flex-wrap items-start justify-between gap-4">
            <div className="flex min-w-0 items-start gap-3.5">
              <div className="flex h-12 w-12 shrink-0 items-center justify-center rounded-[13px] bg-gradient-to-br from-[#377AFF] to-[#1148EF] text-white shadow-[0_6px_16px_rgba(23,95,250,0.28)]">
                {roleTab === "asr" ? (
                  <Cpu className="h-6 w-6" strokeWidth={1.9} />
                ) : (
                  <Sparkles className="h-6 w-6" strokeWidth={1.9} />
                )}
              </div>
              <div className="min-w-0">
                <div className="flex flex-wrap items-center gap-2">
                  <strong className="text-[18px] font-semibold tracking-[-0.025em] text-slate-900">
                    {activeEntry.descriptor.displayName}
                  </strong>
                  <span className="inline-flex items-center gap-1 rounded-full bg-[#D9F6E9] px-2.5 py-0.5 text-[11px] font-semibold text-[#097655]">
                    <CheckCircle2 className="h-3 w-3" />
                    {activeEntry.installed ? "当前激活 · 已就绪" : "当前选中 · 待下载"}
                  </span>
                </div>
                <p className="mt-1 max-w-xl text-[12.5px] leading-relaxed text-slate-600">
                  {activeEntry.descriptor.description}
                </p>
                <div className="mt-2.5 flex flex-wrap items-center gap-1.5">
                  <span className="inline-flex items-center gap-1 rounded-full bg-white px-2.5 py-0.5 text-[11px] font-medium text-slate-700 shadow-2xs">
                    <Zap className="h-3 w-3 text-[#235DE2]" />
                    {formatSize(activeEntry.descriptor.artifact?.sizeBytes ?? 0)}
                  </span>
                  {activeEntry.descriptor.capabilities.supportsStreaming && (
                    <span className="rounded-full bg-white px-2.5 py-0.5 text-[11px] font-medium text-slate-700 shadow-2xs">
                      支持实时流式
                    </span>
                  )}
                  {activeEntry.sharedFromLegacy && (
                    <span className="rounded-full bg-white px-2.5 py-0.5 text-[11px] font-medium text-emerald-700 shadow-2xs">
                      零拷贝共享旧库
                    </span>
                  )}
                  {activeEntry.skipCloudPreRouter && (
                    <span className="rounded-full bg-white px-2.5 py-0.5 text-[11px] font-medium text-[#235DE2] shadow-2xs">
                      免云端前置路由
                    </span>
                  )}
                </div>
              </div>
            </div>
          </div>
        </section>
      )}

      {/* Mac Hardware Tier Recommendation Banner */}
      {hwRec && (
        <CalloutBanner
          tone="info"
          icon={Cpu}
          title={hwRec.summary}
          actions={
            <ActionButton
              variant="primary"
              size="sm"
              onClick={() =>
                onPatchSettings({
                  activeLlmModelId: hwRec.recommendedLlmId,
                  activeAsrModelId: hwRec.recommendedAsrId,
                })
              }
            >
              一键应用推荐档位
            </ActionButton>
          }
        />
      )}

      {/* Custom Local GGUF / Online Model Form */}
      {showAddCustom && (
        <section className="votype-card space-y-3 p-4 ring-1 ring-blue-200/80">
          <div className="text-[13px] font-semibold text-slate-900">
            登记自定义本地 GGUF 或在线模型
          </div>
          <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-3">
            <input
              type="text"
              value={customForm.id}
              onChange={(e) => setCustomForm({ ...customForm, id: e.target.value })}
              placeholder="模型 ID（如 openai::gpt-4.1）"
              className="h-8 rounded-lg border border-slate-200 bg-white px-2.5 text-xs"
            />
            <input
              type="text"
              value={customForm.displayName}
              onChange={(e) =>
                setCustomForm({ ...customForm, displayName: e.target.value })
              }
              placeholder="显示名称（如 我的本地 Qwen3）"
              className="h-8 rounded-lg border border-slate-200 bg-white px-2.5 text-xs"
            />
            <SelectField
              value={customForm.runtime}
              onChange={(e) => {
                const rt = e.target.value as CustomModelInput["runtime"];
                setCustomForm({
                  ...customForm,
                  runtime: rt,
                  role: rt.includes("asr") ? "asr" : "llm",
                  providerId: rt.startsWith("local") ? "local_llm" : "openai",
                });
              }}
            >
              <option value="local_llm_gguf">本地润色 GGUF（LLM）</option>
              <option value="local_asr_gguf">本地识别 GGUF（ASR）</option>
              <option value="online_llm">在线润色模型（LLM）</option>
              <option value="online_asr">在线识别模型（ASR）</option>
            </SelectField>
          </div>
          <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
            <input
              type="text"
              value={customForm.localPath ?? ""}
              onChange={(e) =>
                setCustomForm({ ...customForm, localPath: e.target.value })
              }
              placeholder="本地 GGUF 绝对路径或文件名（在线模型可留空）"
              className="h-8 rounded-lg border border-slate-200 bg-white px-2.5 text-xs"
            />
            <input
              type="text"
              value={customForm.providerId}
              onChange={(e) =>
                setCustomForm({ ...customForm, providerId: e.target.value })
              }
              placeholder="服务商 ID（如 local_llm / openai / deepseek）"
              className="h-8 rounded-lg border border-slate-200 bg-white px-2.5 text-xs"
            />
          </div>
          <div className="flex justify-end gap-2">
            <button
              type="button"
              onClick={() => setShowAddCustom(false)}
              className="votype-press h-7 rounded-lg border border-slate-200 bg-white px-3 text-xs text-slate-600"
            >
              取消
            </button>
            <button
              type="button"
              onClick={() => void handleSaveCustomModel()}
              className="votype-press h-7 rounded-lg bg-[#2563EB] px-3.5 text-xs font-medium text-white hover:bg-[#1D4ED8]"
            >
              保存并挂入模型池
            </button>
          </div>
        </section>
      )}

      {/* Length Routing + Single-Hotkey Multi-Intent Card */}
      <SettingsGroup
        title="智能模型路由与单热键多意图"
        description="按字数自动分流极速本地/高配模型，并支持单热键自动分流翻译、释义与问答"
      >
        <SettingRow
          title="按字数智能路由（短句极速 / 长文高配）"
          description="超过阈值字数或复杂问答时自动切换至指定强模型，短句保持 1.7B 极速响应"
        >
          <ToggleSwitch
            checked={settings.lengthRoutingEnabled}
            onChange={(v) => onPatchSettings({ lengthRoutingEnabled: v })}
            ariaLabel="开关按字数智能路由"
          />
        </SettingRow>
        {settings.lengthRoutingEnabled && (
          <SettingRow
            title="长文本切换阈值与目标模型"
            description="当听写内容超过设定字数时自动路由到右侧模型"
          >
            <div className="flex flex-wrap items-center gap-2">
              <SelectField
                compact
                value={String(settings.lengthRoutingThresholdChars)}
                onChange={(e) =>
                  onPatchSettings({
                    lengthRoutingThresholdChars: Number(e.target.value),
                  })
                }
              >
                <option value="40">&gt; 40 字</option>
                <option value="80">&gt; 80 字</option>
                <option value="150">&gt; 150 字</option>
                <option value="300">&gt; 300 字</option>
              </SelectField>
              <SelectField
                compact
                value={settings.longTextLlmModelId ?? ""}
                onChange={(e) =>
                  onPatchSettings({
                    longTextLlmModelId: e.target.value || null,
                  })
                }
                className="max-w-[200px]"
              >
                <option value="">选择高配/云端模型…</option>
                {llmModels.map((m) => (
                  <option key={m.descriptor.id} value={m.descriptor.id}>
                    {m.descriptor.displayName}
                  </option>
                ))}
              </SelectField>
            </div>
          </SettingRow>
        )}
        <SettingRow
          title="单热键多意图自动分流（翻译 / 释义 / 问答）"
          description="开启后直接口述「翻译成英文…」「什么是…」「问一下…」，无需额外快捷键自动分流上屏或弹解答卡片"
        >
          <ToggleSwitch
            checked={settings.singleHotkeyMultiIntentEnabled}
            onChange={(v) =>
              onPatchSettings({ singleHotkeyMultiIntentEnabled: v })
            }
            ariaLabel="开关单热键多意图分流"
          />
        </SettingRow>
      </SettingsGroup>

      {/* Library Filter & Search Bar */}
      <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
        <div className="flex items-center gap-2">
          <h2 className="text-[14px] font-semibold text-slate-900">
            模型库（{filtered.length}）
          </h2>
          <SelectField
            compact
            aria-label="筛选模型安装状态"
            value={installFilter}
            onChange={(e) =>
              setInstallFilter(e.target.value as "all" | "installed" | "available")
            }
          >
            <option value="all">全部模型</option>
            <option value="installed">已安装就绪</option>
            <option value="available">可下载模型</option>
          </SelectField>
        </div>
        <div className="relative w-[220px]">
          <Search className="pointer-events-none absolute top-2 left-2.5 h-3.5 w-3.5 text-slate-400" />
          <input
            type="text"
            value={modelQuery}
            onChange={(e) => setModelQuery(e.target.value)}
            placeholder="搜索模型名称或特性…"
            aria-label="搜索模型库"
            className="votype-input w-full pr-3 pl-8"
          />
        </div>
      </div>

      <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
        {filtered.map((entry) => {
          const d = entry.descriptor;
          const active =
            d.role === "asr"
              ? settings.activeAsrModelId === d.id
              : settings.activeLlmModelId === d.id;
          const dl = downloads[d.id];
          const canDownload =
            !entry.installed && d.artifact != null && d.artifact.urls.length > 0;
          const isDownloading = dl?.status === "downloading";

          const metaParts: string[] = [];
          if (entry.sharedFromLegacy) metaParts.push("共享旧库");
          if (entry.skipCloudPreRouter) metaParts.push("免云预路由");
          if (d.capabilities.supportsStreaming) metaParts.push("支持流式");

          return (
            <div
              key={d.id}
              className={`votype-card votype-card-interactive flex flex-col justify-between p-4 ${
                active
                  ? "bg-blue-50/25 shadow-[0_1px_3px_rgba(37,99,235,0.12),0_0_0_1.5px_rgba(37,99,235,0.52)]"
                  : ""
              }`}
            >
              <div>
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="flex items-center gap-2">
                      <span
                        className={`h-2 w-2 shrink-0 rounded-full ${
                          entry.installed ? "bg-emerald-500" : "bg-slate-300"
                        }`}
                      />
                      <h3 className="truncate text-[14px] font-semibold tracking-[-0.01em] text-slate-900">
                        {d.displayName}
                      </h3>
                    </div>
                    <div className="mt-1 pl-4 text-[11px] text-slate-500">
                      {entry.installed ? "已就绪" : "未下载"}
                      {metaParts.length > 0 && ` · ${metaParts.join(" · ")}`}
                    </div>
                  </div>
                  <div className="flex shrink-0 items-center gap-1.5">
                    {active && <StatusBadge tone="info">使用中</StatusBadge>}
                    <span className="tabular-nums rounded-md bg-slate-100/90 px-1.5 py-0.5 text-[11px] font-medium text-slate-500">
                      {formatSize(d.artifact?.sizeBytes ?? 0)}
                    </span>
                  </div>
                </div>

                <p className="mt-2.5 pl-4 text-[12px] leading-relaxed text-slate-600">
                  {d.description}
                </p>

                {dl && (
                  <div className="mt-3 space-y-1 pl-4">
                    <div className="flex items-center justify-between text-[11px]">
                      <span
                        className={
                          dl.status === "error"
                            ? "text-rose-600"
                            : dl.status === "completed"
                              ? "text-emerald-700"
                              : "text-[#2563EB]"
                        }
                      >
                        {dl.status === "error"
                          ? dl.message ?? "下载失败"
                          : dl.status === "completed"
                            ? "下载并校验通过"
                            : dl.resumed
                              ? `断点续传 ${dl.percent.toFixed(1)}%`
                              : `下载中 ${dl.percent.toFixed(1)}%`}
                      </span>
                      {dl.totalBytes && dl.status === "downloading" && (
                        <span className="tabular-nums text-slate-400">
                          {formatSize(dl.downloadedBytes)} / {formatSize(dl.totalBytes)}
                        </span>
                      )}
                    </div>
                    {dl.status === "downloading" && (
                      <div className="h-1.5 w-full overflow-hidden rounded-full bg-slate-100">
                        <div
                          className="h-full rounded-full bg-[#2563EB] transition-[width] duration-200"
                          style={{ width: `${Math.max(4, dl.percent)}%` }}
                        />
                      </div>
                    )}
                  </div>
                )}
              </div>

              <div className="mt-4 flex items-center justify-between gap-2 border-t border-slate-100 pt-3">
                <span className="truncate font-mono text-[10.5px] text-slate-400">
                  {d.id}
                </span>
                <div className="flex items-center gap-1.5">
                  {customIds.has(d.id) && (
                    <button
                      type="button"
                      onClick={() => void handleDeleteCustomModel(d.id)}
                      title="删除自定义模型"
                      className="votype-press inline-flex h-7 w-7 items-center justify-center rounded-lg border border-slate-200/90 bg-white text-slate-400 hover:border-rose-200 hover:bg-rose-50 hover:text-rose-600"
                    >
                      <Trash2 className="h-3.5 w-3.5" strokeWidth={1.85} />
                    </button>
                  )}
                  {canDownload && (
                    <button
                      type="button"
                      disabled={isDownloading}
                      onClick={() => void handleDownload(d.id)}
                      className="votype-press inline-flex h-7 items-center gap-1 rounded-lg border border-blue-200 bg-blue-50 px-2.5 text-[11.5px] font-medium text-[#2563EB] hover:bg-blue-100/70 disabled:opacity-60"
                    >
                      {isDownloading ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Download className="h-3.5 w-3.5" />
                      )}
                      {isDownloading ? "下载中" : "一键下载"}
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={() =>
                      onPatchSettings(
                        d.role === "asr"
                          ? { activeAsrModelId: d.id }
                          : { activeLlmModelId: d.id }
                      )
                    }
                    className={`votype-press inline-flex h-7 items-center gap-1 rounded-lg px-3 text-[11.5px] font-medium ${
                      active
                        ? "bg-[#2563EB] text-white"
                        : "border border-slate-200/90 bg-white text-slate-700 hover:border-slate-300 hover:bg-slate-50"
                    }`}
                  >
                    {active && <Check className="h-3.5 w-3.5" strokeWidth={2.2} />}
                    {active ? "当前激活" : "切换使用"}
                  </button>
                </div>
              </div>
            </div>
          );
        })}
      </div>

      {/* Local Model Storage Footprint Strip (from Votype reference design) */}
      <div className="votype-card flex flex-wrap items-center gap-3 px-4 py-3 text-[12px] text-slate-600">
        <span className="inline-flex items-center gap-1.5 font-medium text-slate-700">
          <HardDrive className="h-3.5 w-3.5 text-[#235DE2]" />
          本地模型存储占用
        </span>
        <div className="h-2 min-w-[140px] flex-1 overflow-hidden rounded-full bg-slate-100">
          <div
            className="h-full rounded-full bg-[#235DE2] transition-[width] duration-300"
            style={{
              width: `${Math.min(100, Math.max(4, (totalInstalledLocalBytes / (16 * 1e9)) * 100))}%`,
            }}
          />
        </div>
        <span className="tabular-nums font-medium text-slate-700">
          已占 {formatSize(totalInstalledLocalBytes)}（含零拷贝共享旧库）
        </span>
      </div>
    </div>
  );
}
