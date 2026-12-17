import { useEffect, useState } from "react";
import {
  AudioWaveform,
  Clipboard,
  Database,
  Eye,
  Globe,
  Headphones,
  Languages,
  MemoryStick,
  Mic,
  Power,
  Radio,
  Scissors,
  Search,
  ShieldCheck,
  Sparkles,
  Square,
  Volume2,
  VolumeX,
  Wand2,
  X,
} from "lucide-react";
import { desktopApi } from "../../api";
import type {
  AppSettings,
  BootstrapState,
  LegacyImportReport,
  MediaAudioPolicyId,
  QuickTranslateLangId,
} from "../../types";
import { CapsuleStylePicker } from "../ui/CapsuleStylePicker";
import { AcousticGuideCard } from "../ui/AcousticGuideCard";
import {
  ActionButton,
  PageHeader,
  SegmentedControl,
  SelectField,
  SettingRow,
  SettingsGroup,
  ToggleSwitch,
} from "../ui/Primitives";

export function GeneralView({
  bootstrap,
  importReport,
  importing,
  onPatchSettings,
  onTriggerLegacyImport,
}: {
  bootstrap: BootstrapState;
  importReport: LegacyImportReport | null;
  importing: boolean;
  onPatchSettings: (patch: Partial<AppSettings>) => void;
  onTriggerLegacyImport: () => void;
}) {
  const { settings } = bootstrap;
  const [devices, setDevices] = useState<string[]>([]);
  const [sectionTab, setSectionTab] = useState<
    "all" | "capsule" | "audio" | "polish" | "system"
  >("all");
  const [settingQuery, setSettingQuery] = useState("");
  const [micTesting, setMicTesting] = useState(false);
  const [micRms, setMicRms] = useState(0);
  const [micTestError, setMicTestError] = useState<string | null>(null);
  const [blacklistText, setBlacklistText] = useState(() =>
    (settings.insertBlacklistApps ?? []).join(", ")
  );

  useEffect(() => {
    void desktopApi.listAudioInputDevices().then(setDevices);
  }, []);

  useEffect(() => {
    if (!micTesting) {
      setMicRms(0);
      return;
    }
    let unlisten: (() => void) | null = null;
    void desktopApi
      .onMicLevel((rms) => {
        setMicRms((prev) => prev * 0.3 + Math.min(1, Math.pow(Math.max(0, rms * 11), 0.55)) * 0.7);
      })
      .then((fn) => {
        unlisten = fn;
      });
    return () => {
      unlisten?.();
      void desktopApi.stopMicMonitor();
    };
  }, [micTesting]);

  const toggleMicTest = async () => {
    setMicTestError(null);
    if (micTesting) {
      setMicTesting(false);
      await desktopApi.stopMicMonitor();
      return;
    }
    try {
      await desktopApi.startMicMonitor(settings.preferredMicDevice ?? null);
      setMicTesting(true);
    } catch (err) {
      setMicTestError(err instanceof Error ? err.message : String(err));
      setMicTesting(false);
    }
  };

  const effectiveMediaPolicy: MediaAudioPolicyId =
    settings.mediaAudioPolicy ??
    (settings.muteMediaWhileRecording ? "mute" : "off");

  const q = settingQuery.trim().toLowerCase();
  const matchGroup = (tab: "capsule" | "audio" | "polish" | "system", keywords: string) => {
    if (q) return keywords.toLowerCase().includes(q);
    return sectionTab === "all" || sectionTab === tab;
  };
  const showCapsule = matchGroup(
    "capsule",
    "悬浮胶囊 动效 外观 主题 浅色 深色 刘海 灵动岛 位置 鼠标 底部 极光 星尘 声栅 流体"
  );
  const showAudio = matchGroup(
    "audio",
    "音频 预缓冲 防吞首字 麦克风 测试收音 电平 提示音 音量 媒体 闪避 降音 静音 蓝牙 airpods 合盖 增益 降噪 分段 语种 自动停录"
  );
  const showPolish = matchGroup(
    "polish",
    "智能润色 快捷语音翻译 英文 日文 韩文 中文 脱敏 隐私 vision ocr 屏幕热词 选区改写 上屏 剪贴板 粘贴 黑名单"
  );
  const showSystem = matchGroup(
    "system",
    "粘贴 上屏 剪贴板 黑名单 开机自启 静默 托盘 语言 主题 外观 内存 webview 侧车 释放 录音 保留 清理 旧版 导入 迁移"
  );

  useEffect(() => {
    setBlacklistText((settings.insertBlacklistApps ?? []).join(", "));
  }, [settings.insertBlacklistApps]);

  const commitBlacklist = () => {
    const parsed = blacklistText
      .split(/[,，\n]/)
      .map((s) => s.trim())
      .filter(Boolean);
    onPatchSettings({ insertBlacklistApps: parsed });
  };

  return (
    <div className="space-y-5">
      <PageHeader
        title="通用设置"
        description="控制悬浮胶囊动效外观、音频采集预缓冲、智能润色、隐私脱敏、看屏热词、内存回收与旧版数据只读导入。"
        actions={
          <div className="relative w-[220px]">
            <Search className="pointer-events-none absolute top-2 left-2.5 h-3.5 w-3.5 text-slate-400" />
            <input
              type="text"
              value={settingQuery}
              onChange={(e) => setSettingQuery(e.target.value)}
              placeholder="搜索设置（如 刘海 / 闪避 / 翻译）"
              aria-label="搜索通用设置"
              className="votype-input w-full pr-7 pl-8"
            />
            {settingQuery && (
              <button
                type="button"
                aria-label="清空设置搜索"
                onClick={() => setSettingQuery("")}
                className="absolute top-1.5 right-1.5 rounded p-0.5 text-slate-400 hover:bg-slate-100 hover:text-slate-700"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            )}
          </div>
        }
      />

      {!q && (
        <div className="flex flex-wrap items-center gap-1.5">
          {(
            [
              ["all", "全部设置"],
              ["capsule", "胶囊外观"],
              ["audio", "听写与音频"],
              ["polish", "润色与翻译"],
              ["system", "上屏与数据"],
            ] as const
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              aria-pressed={sectionTab === id}
              onClick={() => setSectionTab(id)}
              className={`votype-press rounded-[8px] px-3 py-1.5 text-[12.5px] font-medium transition-colors ${
                sectionTab === id
                  ? "bg-[#EEF4FF] text-[#235DE2] ring-1 ring-[#D4E1FF]"
                  : "text-slate-600 hover:bg-slate-100 hover:text-slate-900"
              }`}
            >
              {label}
            </button>
          ))}
        </div>
      )}

      {q && !showCapsule && !showAudio && !showPolish && !showSystem && (
        <div className="votype-card p-8 text-center text-xs text-slate-500">
          未找到与「{settingQuery}」匹配的设置项，试试搜索“刘海”“闪避”“翻译”或“内存”。
        </div>
      )}

      {showCapsule && (
        <CapsuleStylePicker
          effect={settings.capsuleEffect ?? "aurora_ribbon"}
          theme={settings.capsuleTheme ?? "light"}
          anchor={settings.capsuleAnchor ?? "cursor"}
          onChangeEffect={(capsuleEffect) => onPatchSettings({ capsuleEffect })}
          onChangeTheme={(capsuleTheme) => onPatchSettings({ capsuleTheme })}
          onChangeAnchor={(capsuleAnchor) => onPatchSettings({ capsuleAnchor })}
        />
      )}

      {showAudio && <SettingsGroup title="音频采集与防吞首字">
        <SettingRow
          icon={Radio}
          title="250ms 常驻环形预缓冲"
          description="待命保留最近 250ms 音频环，按下热键瞬间补回开头半拍字音，防止吞掉第一个字"
        >
          <ToggleSwitch
            checked={settings.prerollEnabled}
            onChange={(v) => onPatchSettings({ prerollEnabled: v })}
            ariaLabel="启用 250ms 环形预缓冲"
          />
        </SettingRow>
        <SettingRow
          icon={Mic}
          title="指定麦克风输入设备"
          description="可固定使用外接 USB 或蓝牙麦克风，默认跟随系统输入设备"
        >
          <div className="flex flex-wrap items-center gap-2">
            <SelectField
              aria-label="选择麦克风输入设备"
              value={settings.preferredMicDevice ?? ""}
              onChange={(e) => {
                const nextDev = e.target.value ? e.target.value : null;
                if (micTesting) {
                  setMicTesting(false);
                  void desktopApi.stopMicMonitor();
                }
                onPatchSettings({ preferredMicDevice: nextDev });
              }}
              className="w-[190px]"
            >
              <option value="">跟随系统默认麦克风</option>
              {devices.map((dev) => (
                <option key={dev} value={dev}>
                  {dev}
                </option>
              ))}
            </SelectField>
            <button
              type="button"
              onClick={() => void toggleMicTest()}
              className={`votype-press inline-flex h-8 items-center gap-1.5 rounded-lg border px-2.5 text-[11.5px] font-medium transition-colors ${
                micTesting
                  ? "border-rose-200 bg-rose-50 text-rose-700 hover:bg-rose-100/70"
                  : "border-slate-200/90 bg-white text-slate-700 hover:bg-slate-50"
              }`}
            >
              {micTesting ? (
                <>
                  <Square className="h-3 w-3 fill-current" />
                  停止测试
                </>
              ) : (
                <>
                  <Mic className="h-3 w-3" />
                  测试收音
                </>
              )}
            </button>
          </div>
        </SettingRow>
        {(micTesting || micTestError) && (
          <div className="border-t border-slate-100 bg-slate-50/55 px-4 py-2.5">
            {micTestError ? (
              <p className="text-[11.5px] text-rose-600">{micTestError}</p>
            ) : (
              <div className="flex items-center gap-3">
                <span className="shrink-0 text-[11px] font-medium text-slate-600">
                  实时收音电平
                </span>
                <div className="flex flex-1 items-center gap-1">
                  {Array.from({ length: 24 }).map((_, idx) => {
                    const threshold = (idx + 1) / 24;
                    const lit = micRms >= threshold - 0.03;
                    const barColor =
                      idx >= 19
                        ? "bg-rose-500"
                        : idx >= 13
                          ? "bg-amber-400"
                          : "bg-emerald-500";
                    return (
                      <span
                        key={idx}
                        className={`h-2.5 flex-1 rounded-sm transition-colors duration-75 ${
                          lit ? barColor : "bg-slate-200/80"
                        }`}
                      />
                    );
                  })}
                </div>
                <span className="w-12 text-right font-mono text-[11px] tabular-nums text-slate-500">
                  {Math.round(micRms * 100)}%
                </span>
              </div>
            )}
          </div>
        )}
        <SettingRow
          icon={Volume2}
          title="开录 / 停录轻提示音"
          description="在按键启动与停止听写时播放轻微系统反馈音效（测试模式自动静音）"
        >
          <div className="flex flex-wrap items-center gap-2">
            <SelectField
              aria-label="提示音主题"
              value={settings.soundTheme ?? "crisp"}
              onChange={(e) =>
                onPatchSettings({
                  soundTheme: e.target.value as AppSettings["soundTheme"],
                })
              }
              className="w-[116px]"
            >
              <option value="crisp">清脆 Crisp</option>
              <option value="soft">柔和 Soft</option>
              <option value="glass">玻璃 Glass</option>
            </SelectField>
            <input
              type="range"
              aria-label="提示音音量"
              min={0}
              max={1}
              step={0.05}
              value={settings.soundVolume ?? 0.65}
              onChange={(e) =>
                onPatchSettings({ soundVolume: Number(e.target.value) })
              }
              className="h-1.5 w-20 accent-[#2563EB]"
            />
            <span className="w-8 text-right text-[11px] tabular-nums text-slate-500">
              {Math.round((settings.soundVolume ?? 0.65) * 100)}%
            </span>
            <ToggleSwitch
              checked={settings.soundFeedbackEnabled}
              onChange={(v) => onPatchSettings({ soundFeedbackEnabled: v })}
              ariaLabel="开关录音提示音"
            />
          </div>
        </SettingRow>
        <SettingRow
          icon={VolumeX}
          title="录音时系统媒体音频策略"
          description="闪避降音会柔和压低媒体音量至约 22%（蓝牙耳机 28%）并在停录后精准还原，不突兀断声"
        >
          <SegmentedControl
            size="sm"
            ariaLabel="录音时系统媒体处理策略"
            value={effectiveMediaPolicy}
            onChange={(v) => {
              const policy = v as MediaAudioPolicyId;
              onPatchSettings({
                mediaAudioPolicy: policy,
                muteMediaWhileRecording: policy === "mute",
              });
            }}
            options={[
              { value: "off", label: "不处理" },
              { value: "duck", label: "闪避降音" },
              { value: "mute", label: "完全静音" },
            ]}
          />
        </SettingRow>
        <SettingRow
          icon={Headphones}
          title="AirPods 蓝牙避让与合盖外接麦切换"
          description="佩戴 AirPods 时自动避开蓝牙 HFP 音质劣化，合盖外接显示器时优先选用指定桌面麦"
        >
          <div className="flex flex-wrap items-center gap-2">
            <SelectField
              aria-label="合盖优先外接麦克风"
              value={settings.clamshellMicDevice ?? ""}
              onChange={(e) =>
                onPatchSettings({
                  clamshellMicDevice: e.target.value ? e.target.value : null,
                })
              }
              className="w-[165px]"
            >
              <option value="">合盖不指定</option>
              {devices.map((dev) => (
                <option key={dev} value={dev}>
                  {dev}
                </option>
              ))}
            </SelectField>
            <ToggleSwitch
              checked={settings.airpodsModeEnabled}
              onChange={(v) => onPatchSettings({ airpodsModeEnabled: v })}
              ariaLabel="开启 AirPods 蓝牙避让"
            />
          </div>
        </SettingRow>
        <SettingRow
          icon={AudioWaveform}
          title="输入音频自动增益与高通降噪"
          description="对偏小声的麦克风自动执行 80Hz 低频滤噪与软膝盖 RMS 增益归一化，提升识别稳定度"
        >
          <ToggleSwitch
            checked={settings.audioAutoEnhanceEnabled}
            onChange={(v) => onPatchSettings({ audioAutoEnhanceEnabled: v })}
            ariaLabel="启用音频自动增强"
          />
        </SettingRow>
        <SettingRow
          icon={Scissors}
          title="长音频 VAD 自动分段转写（> 28 秒）"
          description="超过 28 秒的长口述或导入音频按静音谷底分段并重叠拼接，规避单段 30 秒识别上限"
        >
          <ToggleSwitch
            checked={settings.longFormChunkingEnabled}
            onChange={(v) => onPatchSettings({ longFormChunkingEnabled: v })}
            ariaLabel="启用长音频分段转写"
          />
        </SettingRow>
        <SettingRow
          icon={Globe}
          title="语音识别默认语种"
          description="自动侦测支持中英混说；明确指定主语种可降低口音误判"
        >
          <SelectField
            aria-label="语音识别语种"
            value={settings.asrLanguage ?? "auto"}
            onChange={(e) =>
              onPatchSettings({
                asrLanguage: e.target.value,
                autoDetectLanguage: e.target.value === "auto",
              })
            }
            className="w-[175px]"
          >
            <option value="auto">自动识别（中英混说）</option>
            <option value="zh">简体中文（zh）</option>
            <option value="en">English（en）</option>
            <option value="ja">日本語（ja）</option>
            <option value="ko">한국어（ko）</option>
          </SelectField>
        </SettingRow>
        <SettingRow
          title="静音自动停录"
          description="说完停顿超过设定时长后自动结束录音并上屏，避免忘记再按快捷键"
        >
          <SelectField
            aria-label="静音自动停录时长"
            value={settings.autoStopSilenceMs}
            onChange={(e) =>
              onPatchSettings({ autoStopSilenceMs: Number(e.target.value) })
            }
            className="w-[180px]"
          >
            <option value={0}>关闭（手动停录）</option>
            <option value={1500}>静音 1.5 秒自动停录</option>
            <option value={2500}>静音 2.5 秒自动停录</option>
            <option value={4000}>静音 4.0 秒自动停录</option>
          </SelectField>
        </SettingRow>
        <AcousticGuideCard
          prerollEnabled={settings.prerollEnabled}
          mediaPolicy={effectiveMediaPolicy}
        />
      </SettingsGroup>}

      {showPolish && <SettingsGroup title="智能润色与上下文保护">
        <SettingRow
          icon={Sparkles}
          title="启用智能润色"
          description="使用统一模型池当前选中的润色模型去口癖、补标点并清洗思考/意图标签"
        >
          <ToggleSwitch
            checked={settings.polishEnabled}
            onChange={(v) => onPatchSettings({ polishEnabled: v })}
            ariaLabel="启用智能润色"
          />
        </SettingRow>
        <SettingRow
          icon={Languages}
          title="快捷语音翻译目标语种"
          description="开启后普通听写自动实时译为目标语种上屏；也可在菜单栏托盘中零开窗直切"
        >
          <SelectField
            aria-label="快捷语音翻译目标语种"
            value={settings.quickTranslateTargetLang ?? "off"}
            onChange={(e) =>
              onPatchSettings({
                quickTranslateTargetLang: e.target.value as QuickTranslateLangId,
              })
            }
            className="w-[185px]"
          >
            <option value="off">关闭（正常润色）</option>
            <option value="en">实时译为英文（EN）</option>
            <option value="ja">实时译为日文（JA）</option>
            <option value="ko">实时译为韩文（KO）</option>
            <option value="zh">实时译为中文（ZH）</option>
          </SelectField>
        </SettingRow>
        <SettingRow
          icon={ShieldCheck}
          title="纯 Rust 零依赖本地脱敏"
          description="发送上下文或写入学习样本前自动遮蔽 API Key、Token、手机号、身份证与银行卡"
        >
          <ToggleSwitch
            checked={settings.privacyRedactionEnabled}
            onChange={(v) => onPatchSettings({ privacyRedactionEnabled: v })}
            ariaLabel="启用隐私脱敏"
          />
        </SettingRow>
        <SettingRow
          icon={Eye}
          title="系统原生 Vision OCR 屏幕热词兜底"
          description="无额外模型体积；按英文 10 词 / 中文 6 词独立配额提取当前窗口热词（永不落盘）"
        >
          <ToggleSwitch
            checked={settings.visionOcrFallbackEnabled}
            onChange={(v) => onPatchSettings({ visionOcrFallbackEnabled: v })}
            ariaLabel="启用 Vision OCR"
          />
        </SettingRow>
        <SettingRow
          icon={Wand2}
          title="全局选区语音原地改写"
          description="外部软件选中文字后通过语音直接改写，目标变更或只读控件时自动剪贴板兜底"
        >
          <ToggleSwitch
            checked={settings.globalSelectionRewriteEnabled}
            onChange={(v) =>
              onPatchSettings({ globalSelectionRewriteEnabled: v })
            }
            ariaLabel="启用全局选区改写"
          />
        </SettingRow>
      </SettingsGroup>}

      {showSystem && <SettingsGroup title="粘贴上屏、启动与界面外观">
        <SettingRow
          icon={Clipboard}
          title="文字上屏方式"
          description="剪贴板粘贴兼容几乎全部软件；直接键入适合屏蔽 Cmd+V 的终端或远程桌面"
        >
          <SelectField
            aria-label="文字上屏方式"
            value={settings.pasteMethod ?? "clipboard"}
            onChange={(e) =>
              onPatchSettings({
                pasteMethod: e.target.value as AppSettings["pasteMethod"],
              })
            }
            className="w-[185px]"
          >
            <option value="clipboard">安全剪贴板粘贴（推荐）</option>
            <option value="direct_type">直接键盘逐字键入</option>
          </SelectField>
        </SettingRow>
        <SettingRow
          title="剪贴板还原策略与历史上限"
          description="粘贴后默认 450ms 自动还原原有剪贴板；可按需保留最新识别结果方便再次 Cmd+V"
        >
          <div className="flex flex-wrap items-center gap-2">
            <SelectField
              aria-label="剪贴板还原策略"
              value={settings.clipboardRestorePolicy ?? "restore"}
              onChange={(e) =>
                onPatchSettings({
                  clipboardRestorePolicy: e.target
                    .value as AppSettings["clipboardRestorePolicy"],
                })
              }
              className="w-[155px]"
            >
              <option value="restore">还原原剪贴板</option>
              <option value="keep_result">保留识别结果</option>
            </SelectField>
            <SelectField
              aria-label="历史记录上限"
              value={settings.historyLimit ?? 5000}
              onChange={(e) =>
                onPatchSettings({ historyLimit: Number(e.target.value) })
              }
              className="w-[130px]"
            >
              <option value={1000}>保留 1,000 条</option>
              <option value={5000}>保留 5,000 条</option>
              <option value={20000}>保留 20,000 条</option>
            </SelectField>
          </div>
        </SettingRow>
        <SettingRow
          title="自动上屏黑名单应用"
          description="逗号分隔应用名称（如 1Password, Keychain Access）；命中时仅复制不自动粘贴"
        >
          <div className="flex items-center gap-1.5">
            <input
              type="text"
              value={blacklistText}
              onChange={(e) => setBlacklistText(e.target.value)}
              onBlur={commitBlacklist}
              placeholder="如 1Password, Bitwarden"
              className="h-8 w-[205px] rounded-lg border border-slate-200/90 bg-white px-2.5 text-xs text-slate-700"
            />
            <button
              type="button"
              onClick={commitBlacklist}
              className="votype-press h-8 rounded-lg border border-slate-200/90 bg-white px-2.5 text-[11.5px] font-medium text-slate-700 hover:bg-slate-50"
            >
              保存
            </button>
          </div>
        </SettingRow>
        <SettingRow
          icon={Power}
          title="开机自启与静默托盘启动"
          description="写入 ~/Library/LaunchAgents/com.votype.app.plist，支持登录后隐藏主窗常驻菜单栏"
        >
          <div className="flex items-center gap-3">
            <label className="flex items-center gap-1.5 text-[11.5px] text-slate-600">
              <input
                type="checkbox"
                checked={settings.startHidden}
                onChange={(e) =>
                  onPatchSettings({ startHidden: e.target.checked })
                }
                className="rounded border-slate-300 accent-[#2563EB]"
              />
              静默隐藏启动
            </label>
            <ToggleSwitch
              checked={settings.autostartEnabled}
              onChange={(v) => onPatchSettings({ autostartEnabled: v })}
              ariaLabel="启用开机自启"
            />
          </div>
        </SettingRow>
        <SettingRow
          icon={Globe}
          title="界面语言与外观主题"
          description="工作台默认浅色明皮主题与中文界面；支持随时切换英文或深色外观"
        >
          <div className="flex flex-wrap items-center gap-2">
            <SelectField
              aria-label="界面语言"
              value={settings.uiLanguage ?? "zh"}
              onChange={(e) =>
                onPatchSettings({
                  uiLanguage: e.target.value as AppSettings["uiLanguage"],
                })
              }
              className="w-[115px]"
            >
              <option value="zh">简体中文</option>
              <option value="en">English</option>
            </SelectField>
            <SelectField
              aria-label="外观主题"
              value={settings.theme ?? "light"}
              onChange={(e) =>
                onPatchSettings({
                  theme: e.target.value as AppSettings["theme"],
                })
              }
              className="w-[125px]"
            >
              <option value="light">浅色（默认）</option>
              <option value="dark">深色 Dark</option>
              <option value="system">跟随系统</option>
            </SelectField>
            <SelectField
              aria-label="主色皮肤"
              value={settings.accentSkin ?? "cobalt"}
              onChange={(e) =>
                onPatchSettings({
                  accentSkin: e.target.value as AppSettings["accentSkin"],
                })
              }
              className="w-[132px]"
            >
              <option value="cobalt">冰川蓝（默认）</option>
              <option value="teal">留白青绿</option>
            </SelectField>
          </div>
        </SettingRow>
      </SettingsGroup>}

      {showSystem && <SettingsGroup title="内存、录音清理与数据迁移">
        <SettingRow
          icon={MemoryStick}
          title="关闭主窗口自动销毁 WebView"
          description="关窗仅保留 Rust 微内核、菜单栏托盘与原生悬浮层（后台物理内存 ~30 MiB）"
        >
          <ToggleSwitch
            checked={settings.closeDestroysWebview}
            onChange={(v) => onPatchSettings({ closeDestroysWebview: v })}
            ariaLabel="关窗销毁 WebView"
          />
        </SettingRow>
        <SettingRow
          title="侧车空闲自动释放与录音保留周期"
          description="空闲后自动卸载本地推理侧车释放内存；录音自动清理仅作用于新版隔离目录，绝不碰旧库"
        >
          <div className="flex flex-wrap items-center gap-2">
            <SelectField
              aria-label="侧车空闲超时"
              value={settings.sidecarIdleTimeoutSecs ?? 300}
              onChange={(e) =>
                onPatchSettings({
                  sidecarIdleTimeoutSecs: Number(e.target.value),
                })
              }
              className="w-[138px]"
            >
              <option value={120}>侧车 2 分钟释放</option>
              <option value={300}>侧车 5 分钟释放</option>
              <option value={600}>侧车 10 分钟释放</option>
              <option value={1800}>侧车 30 分钟释放</option>
            </SelectField>
            <SelectField
              aria-label="录音保留天数"
              value={settings.recordingRetentionDays ?? 30}
              onChange={(e) =>
                onPatchSettings({
                  recordingRetentionDays: Number(e.target.value),
                })
              }
              className="w-[132px]"
            >
              <option value={7}>录音保留 7 天</option>
              <option value={30}>录音保留 30 天</option>
              <option value={90}>录音保留 90 天</option>
              <option value={0}>永久保留录音</option>
            </SelectField>
          </div>
        </SettingRow>
        <SettingRow
          icon={Database}
          title="从旧版 com.votype.app 只读无损导入"
          description={
            importReport
              ? `已同步 ${importReport.historyTotalAfter.toLocaleString()} 条历史、${importReport.hotwordsTotalAfter} 条热词，零拷贝共享 ${importReport.sharedAssets.modelsCount} 个旧库模型`
              : "严格使用 SQLite immutable=1 只读模式，幂等可重复运行，旧目录零写入"
          }
        >
          <ActionButton
            variant="primary"
            onClick={onTriggerLegacyImport}
            disabled={importing || !bootstrap.legacyAvailable}
            className="px-3.5"
          >
            {importing ? "导入中…" : "执行只读导入"}
          </ActionButton>
        </SettingRow>
      </SettingsGroup>}
    </div>
  );
}
