import type { MediaAudioPolicyId } from "../../types";

/**
 * Compact dual-diagram acoustic pipeline explainer for GeneralView:
 * 1) 250ms Preroll Ring Buffer before hotkey press (prevents clipped first syllable)
 * 2) Three-phase system media ducking envelope (Before 100% -> During Recording -> Restored 100%)
 */
export function AcousticGuideCard({
  prerollEnabled,
  mediaPolicy,
}: {
  prerollEnabled: boolean;
  mediaPolicy: MediaAudioPolicyId;
}) {
  const duckLevelY = mediaPolicy === "mute" ? 44 : mediaPolicy === "duck" ? 36 : 12;
  const duckLabel =
    mediaPolicy === "mute"
      ? "录音时静音（0%）→ 停录精准恢复"
      : mediaPolicy === "duck"
        ? "录音时柔和闪避至 ~22% → 停录恢复"
        : "保持系统媒体原音量（100%）";

  return (
    <div className="grid grid-cols-1 gap-3 border-t border-slate-100/80 bg-slate-50/55 px-5 py-3.5 md:grid-cols-2">
      {/* Diagram 1: 250ms Preroll Ring Buffer */}
      <div className="rounded-xl border border-slate-200/75 bg-white p-3">
        <div className="flex items-center justify-between text-[11.5px]">
          <span className="font-semibold text-slate-800">
            开头防吞字预缓冲（250ms）
          </span>
          <span
            className={`rounded-full px-1.5 py-0.5 text-[10px] font-medium ${
              prerollEnabled
                ? "bg-emerald-50 text-emerald-700"
                : "bg-slate-100 text-slate-500"
            }`}
          >
            {prerollEnabled ? "已开启" : "已关闭"}
          </span>
        </div>
        <svg
          viewBox="0 0 240 54"
          className="mt-2 h-[54px] w-full"
          aria-hidden="true"
        >
          {/* Preroll shaded window */}
          <rect
            x="22"
            y="8"
            width="58"
            height="34"
            rx="6"
            fill={prerollEnabled ? "rgba(35,93,226,0.10)" : "rgba(148,163,184,0.10)"}
          />
          {/* Keydown vertical trigger line */}
          <line
            x1="80"
            y1="6"
            x2="80"
            y2="44"
            stroke={prerollEnabled ? "#235DE2" : "#94A3B8"}
            strokeWidth="1.4"
            strokeDasharray="3 2"
          />
          {/* Wave bars across preroll + active recording */}
          {[
            28, 36, 44, 52, 60, 68, 75, 88, 96, 104, 112, 120, 128, 136, 144,
            152, 160, 168, 176, 184, 192, 200, 208, 216,
          ].map((x, idx) => {
            const isPre = x < 80;
            const heights = [6, 10, 16, 22, 18, 14, 20, 24, 28, 18, 26, 20, 14, 24, 28, 22, 16, 24, 20, 14, 18, 12, 10, 8];
            const h = heights[idx % heights.length];
            const color = isPre
              ? prerollEnabled
                ? "#3B82F6"
                : "#CBD5E1"
              : "#1E293B";
            return (
              <rect
                key={x}
                x={x}
                y={25 - h / 2}
                width="3"
                height={h}
                rx="1.5"
                fill={color}
                opacity={isPre ? (prerollEnabled ? 0.85 : 0.45) : 0.78}
              />
            );
          })}
          <text x="51" y="51" textAnchor="middle" fontSize="8.5" fill="#64748B">
            -250ms 预录
          </text>
          <text
            x="80"
            y="51"
            textAnchor="middle"
            fontSize="8.5"
            fontWeight="600"
            fill="#235DE2"
          >
            按键
          </text>
          <text x="155" y="51" textAnchor="middle" fontSize="8.5" fill="#64748B">
            正式采集区
          </text>
        </svg>
        <p className="mt-1 text-[10.5px] text-slate-400">
          {prerollEnabled
            ? "环形内存持续保留最近 250ms 音频，抢先开口也不会丢失第一个字。"
            : "关闭后仅从按键瞬间开始录音，抢话时首字可能被截断。"}
        </p>
      </div>

      {/* Diagram 2: 3-Phase Media Ducking Envelope */}
      <div className="rounded-xl border border-slate-200/75 bg-white p-3">
        <div className="flex items-center justify-between text-[11.5px]">
          <span className="font-semibold text-slate-800">
            三阶段背景媒体音量曲线
          </span>
          <span className="text-[10px] font-medium text-[var(--accent)]">
            {mediaPolicy === "mute"
              ? "完全静音"
              : mediaPolicy === "duck"
                ? "闪避降音"
                : "不处理"}
          </span>
        </div>
        <svg
          viewBox="0 0 240 54"
          className="mt-2 h-[54px] w-full"
          aria-hidden="true"
        >
          {/* Reference 100% & 0% guides */}
          <line
            x1="12"
            y1="12"
            x2="228"
            y2="12"
            stroke="#E2E8F0"
            strokeWidth="1"
            strokeDasharray="2 2"
          />
          <line x1="12" y1="44" x2="228" y2="44" stroke="#E2E8F0" strokeWidth="1" />
          {/* Filled envelope under curve */}
          <path
            d={`M 12 12 L 66 12 L 82 ${duckLevelY} L 158 ${duckLevelY} L 174 12 L 228 12 L 228 44 L 12 44 Z`}
            fill={
              mediaPolicy === "off"
                ? "rgba(148,163,184,0.12)"
                : "rgba(35,93,226,0.10)"
            }
          />
          {/* Crisp top envelope stroke */}
          <path
            d={`M 12 12 L 66 12 L 82 ${duckLevelY} L 158 ${duckLevelY} L 174 12 L 228 12`}
            fill="none"
            stroke={mediaPolicy === "off" ? "#94A3B8" : "#235DE2"}
            strokeWidth="2"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
          <circle cx="82" cy={duckLevelY} r="2.8" fill="#235DE2" />
          <circle cx="158" cy={duckLevelY} r="2.8" fill="#235DE2" />
          <text x="38" y="52" textAnchor="middle" fontSize="8.5" fill="#64748B">
            开录前 100%
          </text>
          <text
            x="120"
            y="52"
            textAnchor="middle"
            fontSize="8.5"
            fontWeight="600"
            fill="#235DE2"
          >
            录音中
          </text>
          <text x="202" y="52" textAnchor="middle" fontSize="8.5" fill="#64748B">
            停录恢复
          </text>
        </svg>
        <p className="mt-1 text-[10.5px] text-slate-400">{duckLabel}</p>
      </div>
    </div>
  );
}
