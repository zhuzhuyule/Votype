import { useEffect, useRef, useState } from "react";
import { Check } from "lucide-react";
import type { CapsuleAnchorId, CapsuleEffectId, CapsuleThemeId } from "../../types";
import { SegmentedControl, SettingsGroup } from "./Primitives";

interface CapsulePresetMeta {
  id: CapsuleEffectId;
  tag: string;
  name: string;
  desc: string;
  lightA: string;
  lightB: string;
  darkA: string;
  darkB: string;
}

const PRESETS: CapsulePresetMeta[] = [
  {
    id: "aurora_ribbon",
    tag: "04",
    name: "极光丝带",
    desc: "多层细线随声起伏，润色时收束为流动极光带",
    lightA: "#ea580c",
    lightB: "#e11d48",
    darkA: "#ffae86",
    darkB: "#ff618e",
  },
  {
    id: "stardust",
    tag: "01",
    name: "星尘",
    desc: "微粒随音节散开，润色时飞聚成旋转星环",
    lightA: "#0284c7",
    lightB: "#4f46e5",
    darkA: "#99edff",
    darkB: "#638aff",
  },
  {
    id: "bead_chain",
    tag: "13",
    name: "星尘珠链",
    desc: "珠粒与伴星起伏，润色时收拢为 3D 流星环",
    lightA: "#d97706",
    lightB: "#ea580c",
    darkA: "#fff6d9",
    darkB: "#ff9761",
  },
  {
    id: "acoustic_grid",
    tag: "23",
    name: "声栅丝带",
    desc: "悬空短音柱连成波浪，润色时排齐并逐列亮起",
    lightA: "#0d9488",
    lightB: "#0284c7",
    darkA: "#a4fff0",
    darkB: "#26accc",
  },
  {
    id: "column_refresh",
    tag: "26",
    name: "逐列刷新",
    desc: "格点波形游走，润色时竖向光标逐列翻新波形",
    lightA: "#059669",
    lightB: "#0d9488",
    darkA: "#beffe5",
    darkB: "#26c7a8",
  },
  {
    id: "fluid_dual",
    tag: "原创",
    name: "流体双弦",
    desc: "双层贝塞尔声弦律动，润色时收束为三珠引力轨",
    lightA: "#0ea5e9",
    lightB: "#2563eb",
    darkA: "#38bdf8",
    darkB: "#60a5fa",
  },
];

type PreviewMode = "auto" | "speak" | "polish";

const TAU = Math.PI * 2;
const mix = (a: number, b: number, f: number) => a + (b - a) * f;
const detNoise = (i: number) => {
  const v = Math.sin(i * 77.12) * 4318;
  return v - Math.floor(v);
};

function drawPreviewPill(
  ctx: CanvasRenderingContext2D,
  preset: CapsulePresetMeta,
  theme: CapsuleThemeId,
  t: number,
  p: number,
  v: number
) {
  const W = 220;
  const H = 64;
  ctx.clearRect(0, 0, W, H);
  ctx.save();
  ctx.translate(W / 2, H / 2);

  const isDark = theme === "dark";
  const isOutline = theme === "outline";
  const pillW = mix(174, 118, p);
  const pillH = 38;
  const rx = pillH / 2;

  // Outside drop shadow & frosted pill shell (matched 1:1 with native macOS capsule)
  ctx.save();
  ctx.shadowColor = isDark
    ? "rgba(18, 37, 66, 0.34)"
    : isOutline
      ? "rgba(15, 23, 42, 0.08)"
      : "rgba(20, 40, 83, 0.14)";
  ctx.shadowBlur = isOutline ? 8 : 14;
  ctx.shadowOffsetY = isOutline ? 3 : 5;
  if (isDark) {
    const bgGrad = ctx.createLinearGradient(0, -pillH / 2, 0, pillH / 2);
    bgGrad.addColorStop(0, "#49566b");
    bgGrad.addColorStop(0.75, "#29354b");
    ctx.fillStyle = bgGrad;
  } else if (isOutline) {
    ctx.fillStyle = "#ffffff";
  } else {
    const bgGrad = ctx.createLinearGradient(0, -pillH / 2, 0, pillH / 2);
    bgGrad.addColorStop(0, "#ffffff");
    bgGrad.addColorStop(1, "#f5f8ff");
    ctx.fillStyle = bgGrad;
  }
  ctx.beginPath();
  ctx.roundRect(-pillW / 2, -pillH / 2, pillW, pillH, rx);
  ctx.fill();
  ctx.restore();

  ctx.save();
  ctx.beginPath();
  ctx.roundRect(-pillW / 2, -pillH / 2, pillW, pillH, rx);
  ctx.clip();

  const colA = isDark ? preset.darkA : preset.lightA;
  const colB = isDark ? preset.darkB : preset.lightB;

  if (isDark) {
    const glow = ctx.createRadialGradient(0, 0, 0, 0, 0, pillW * 0.56);
    glow.addColorStop(0, `${colB}3a`);
    glow.addColorStop(1, "rgba(24,25,31,0)");
    ctx.fillStyle = glow;
    ctx.fillRect(-pillW / 2, -pillH / 2, pillW, pillH);
  }

  const grad = ctx.createLinearGradient(-pillW * 0.42, 0, pillW * 0.42, 0);
  grad.addColorStop(0, colB);
  grad.addColorStop(0.5 + 0.24 * Math.sin(t * 3), colA);
  grad.addColorStop(1, colB);
  ctx.fillStyle = grad;
  ctx.strokeStyle = grad;
  ctx.lineCap = "round";
  ctx.lineJoin = "round";

  const halfW = mix(pillW * 0.24, pillW * 0.36, p);
  const halfH = 13.5;

  // Reference coral recording dot (`#fa625b`) on left + tabular `00:08` timer on right (fades out on polish)
  const recVis = Math.max(0, 1 - p * 1.4);
  if (recVis > 0.04) {
    const dotX = -pillW / 2 + 16;
    const pulse = 0.72 + 0.28 * Math.abs(Math.sin(t * 3.8));
    ctx.save();
    ctx.fillStyle = "#fa625b";
    ctx.globalAlpha = 0.22 * pulse * recVis;
    ctx.beginPath();
    ctx.arc(dotX, 0, 5.2, 0, TAU);
    ctx.fill();
    ctx.globalAlpha = 0.96 * recVis;
    ctx.beginPath();
    ctx.arc(dotX, 0, 3.2, 0, TAU);
    ctx.fill();

    // Right divider + tabular timer
    const divX = pillW / 2 - 48;
    ctx.strokeStyle = isDark ? "rgba(177,190,193,0.42)" : "rgba(28,35,48,0.14)";
    ctx.lineWidth = 1;
    ctx.globalAlpha = recVis;
    ctx.beginPath();
    ctx.moveTo(divX, -8.5);
    ctx.lineTo(divX, 8.5);
    ctx.stroke();

    ctx.fillStyle = isDark ? "rgba(248,250,255,0.92)" : "rgba(28,35,48,0.85)";
    ctx.font = "500 11px -apple-system, BlinkMacSystemFont, sans-serif";
    ctx.textBaseline = "middle";
    ctx.fillText("00:08", divX + 8, 0.5);
    ctx.restore();
  }

  ctx.save();
  ctx.translate(mix(-14, 0, p), 0);

  const dot = (x: number, y: number, r: number, a = 1) => {
    ctx.globalAlpha = a;
    ctx.beginPath();
    ctx.arc(x, y, Math.max(0.4, r), 0, TAU);
    ctx.fill();
  };

  if (preset.id === "aurora_ribbon") {
    const layers = 16;
    for (let l = 0; l < layers; l++) {
      const fi = (l / (layers - 1)) * 31;
      ctx.globalAlpha = isDark ? 0.22 : 0.25;
      ctx.lineWidth = 1.1;
      ctx.beginPath();
      for (let s = 0; s <= 30; s++) {
        const x = (s / 30) * 2 - 1;
        const h = 1 - x * x;
        const sy =
          (0.16 + 0.78 * v) *
          Math.sin(6 * x + t * 4 + fi * 0.064) *
          Math.cos(fi * 0.04 + x);
        const py =
          0.5 * Math.sin(4 * x - t * 3) +
          0.24 * Math.cos(x * 7 + fi * 0.1 + t * 3);
        const y = h * mix(sy, py, p) * halfH;
        if (s === 0) ctx.moveTo(x * halfW, y);
        else ctx.lineTo(x * halfW, y);
      }
      ctx.stroke();
    }
  } else if (preset.id === "stardust") {
    for (let i = 0; i < 130; i++) {
      const x = detNoise(i) * 2 - 1;
      const h = 1 - x * x;
      const z = detNoise(i + 501);
      const q = TAU * x + t * 2 + z;
      const px = mix(x * halfW, Math.cos(q) * halfW * (0.44 + z * 0.18), p);
      const py =
        mix(
          h * (0.12 + v * 0.85) * (Math.sin(x * 9 + t * 6) * 0.36 + (z - 0.5) * 1.45),
          Math.sin(q) * (0.44 + z * 0.32) + 0.18 * Math.cos(3 * q + t),
          p
        ) * halfH;
      dot(px, py, 0.65 + detNoise(i + 900) * 1.0, 0.35 + 0.65 * z);
    }
  } else if (preset.id === "bead_chain") {
    const halfN = 9;
    for (let i = -halfN; i <= halfN; i++) {
      const u = i / (halfN + 1);
      const h = 1 - u * u;
      const q = i * 0.52 + t * 6;
      const z = Math.cos(i * 0.83 + t * 3);
      const sx = (i / halfN) * halfW * 0.92;
      const px = mix(sx, halfW * 0.48 * z, p);
      const py = mix(v * 0.78 * h * Math.sin(q), 0.56 * Math.sin(i * 0.83 + t * 3), p) * halfH;
      dot(px, py, mix(1.55 + v * 1.25 * h, 1.75 + 0.75 * z, p), 0.76 + 0.22 * z);
      if (p < 0.95) {
        for (const sgn of [-1, 1]) {
          dot(
            sx,
            (v * 0.72 * h * Math.sin(q) + sgn * 0.52 * v * Math.cos(i * 2 + t * 7)) * halfH,
            1.05,
            (1 - p) * 0.65
          );
        }
      }
    }
  } else if (preset.id === "acoustic_grid") {
    const halfN = 11;
    const sweep = ((t * 0.59) % 1) * 3 - 1.5;
    for (let i = -halfN; i <= halfN; i++) {
      const x = i / halfN;
      const h = 1 - x * x;
      const mid = h * (0.12 + v * 0.48) * Math.sin(5 * x - t * 5);
      const rad = h * (0.11 + v * 0.34 * (1 + 0.38 * Math.sin(7 * x + t * 4)));
      const d = (x - sweep) * 4.8;
      const u = Math.exp(-d * d);
      const y1 = mix(mid - rad, -0.1 - 0.56 * u, p) * halfH;
      const y2 = mix(mid + rad, 0.1 + 0.56 * u, p) * halfH;
      ctx.globalAlpha = mix(0.94, 0.36 + 0.64 * u, p);
      ctx.lineWidth = 2.7;
      ctx.beginPath();
      ctx.moveTo(x * halfW, y1);
      ctx.lineTo(x * halfW, y2);
      ctx.stroke();
    }
  } else if (preset.id === "column_refresh") {
    const halfCols = 8;
    const cyc = t * 0.52;
    const edge = (cyc % 1) * 2.8 - 1.4;
    const pass = Math.floor(cyc) % 2;
    for (let i = -halfCols; i <= halfCols; i++) {
      const x = i / halfCols;
      const h = 1 - x * x;
      const crest = (0.28 + v * 1.65) * h * Math.sin(6 * x - t * 5);
      const z = x - edge;
      const targetRow = (pass ? 1 : -1) * Math.tanh(z * 10) * 1.45 * Math.sin(x * 5);
      const curGlow = Math.exp(-(z * 10) * (z * 10));
      for (let j = -2; j <= 2; j++) {
        const sd = (j - crest) * 1.15;
        const sl = 0.14 + 0.86 * Math.exp(-sd * sd);
        const pd = (j - targetRow) * 1.45;
        const pl = 0.1 + 0.9 * Math.max(Math.exp(-pd * pd), curGlow);
        const power = mix(sl, pl, p);
        dot(x * halfW, j * 4.7, 0.72 + 1.25 * power, power);
      }
    }
  } else {
    // fluid_dual: original Fluid Dual-Harmonic Ribbon -> 3-Bead Tilted Orbital Polish
    if (p < 0.98) {
      const shrink = 1 - p;
      const spanW = halfW * (0.45 + 0.55 * shrink);
      const amp = (2.4 + v * 9.5) * shrink;
      ctx.globalAlpha = 0.16 * shrink;
      ctx.lineWidth = 0.8;
      ctx.beginPath();
      ctx.moveTo(-spanW, 0);
      ctx.lineTo(spanW, 0);
      ctx.stroke();

      for (const [isPrimary, lw, op] of [
        [false, 1.45, 0.56],
        [true, 2.2, 0.96],
      ] as const) {
        ctx.globalAlpha = op * shrink;
        ctx.lineWidth = lw;
        ctx.beginPath();
        for (let s = 0; s <= 32; s++) {
          const u = s / 32;
          const x = -spanW + u * spanW * 2;
          const env = Math.pow(Math.sin(Math.PI * u), 1.6);
          const wave = isPrimary
            ? Math.sin(u * 2.2 * Math.PI + t * 5.2) * 0.64 +
              Math.sin(u * 4.1 * Math.PI - t * 3.2 + 0.4) * 0.36
            : Math.sin(u * 2.5 * Math.PI - t * 4.0 + 1.25) * 0.66 +
              Math.sin(u * 4.4 * Math.PI + t * 2.4) * 0.34;
          const y = wave * env * amp * (isPrimary ? 1 : 0.72);
          if (s === 0) ctx.moveTo(x, y);
          else ctx.lineTo(x, y);
        }
        ctx.stroke();
      }
    }
    if (p > 0.02) {
      const sc = 0.55 + 0.45 * p;
      const orbRx = 23 * sc;
      const orbRy = 7.2 * sc;
      const cosT = Math.cos(-0.19);
      const sinT = Math.sin(-0.19);
      const pt = (a: number) => {
        const ex = orbRx * Math.cos(a);
        const ey = orbRy * Math.sin(a);
        return [ex * cosT - ey * sinT, ex * sinT + ey * cosT, Math.sin(a) * 0.5 + 0.5] as const;
      };
      ctx.globalAlpha = 0.16 * p;
      ctx.lineWidth = 0.9;
      ctx.beginPath();
      for (let i = 0; i <= 28; i++) {
        const [ox, oy] = pt((i / 28) * TAU);
        if (i === 0) ctx.moveTo(ox, oy);
        else ctx.lineTo(ox, oy);
      }
      ctx.stroke();
      const colors = isDark
        ? ["#60a5fa", "#818cf8", "#38bdf8"]
        : ["#2563eb", "#5b67f1", "#0ea5e9"];
      for (let idx = 0; idx < 3; idx++) {
        const a = t * 3.15 + idx * (TAU / 3);
        ctx.fillStyle = colors[idx];
        for (let st = 4; st >= 1; st--) {
          const [tx, ty, td] = pt(a - st * 0.14);
          dot(tx, ty, (1.6 + td) * (1 - (st / 5) * 0.7) * sc, (1 - st / 5) * 0.32 * p);
        }
        const [bx, by, bd] = pt(a);
        dot(bx, by, (2.0 + 1.3 * bd) * sc, (0.55 + 0.45 * bd) * p);
      }
    }
  }
  ctx.restore(); // undo wave center shift
  ctx.restore(); // undo clip

  // Crisp hairline glass border
  ctx.strokeStyle = isDark
    ? "rgba(255,255,255,0.2)"
    : isOutline
      ? "#ccd8e9"
      : "rgba(15,23,42,0.13)";
  ctx.lineWidth = 1;
  ctx.beginPath();
  ctx.roundRect(-pillW / 2 + 0.5, -pillH / 2 + 0.5, pillW - 1, pillH - 1, rx - 0.5);
  ctx.stroke();
  ctx.restore();
}

export function CapsuleStylePicker({
  effect,
  theme,
  anchor,
  onChangeEffect,
  onChangeTheme,
  onChangeAnchor,
}: {
  effect: CapsuleEffectId;
  theme: CapsuleThemeId;
  anchor: CapsuleAnchorId;
  onChangeEffect: (next: CapsuleEffectId) => void;
  onChangeTheme: (next: CapsuleThemeId) => void;
  onChangeAnchor: (next: CapsuleAnchorId) => void;
}) {
  const [previewMode, setPreviewMode] = useState<PreviewMode>("auto");
  const canvasRefs = useRef<Record<string, HTMLCanvasElement | null>>({});
  const heroCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const activePreset = PRESETS.find((p) => p.id === effect) ?? PRESETS[0];

  useEffect(() => {
    const reduced =
      typeof window !== "undefined" &&
      window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    let raf = 0;
    let t = 0;
    let polishVal = previewMode === "polish" ? 1 : 0;
    let last = performance.now();

    const frame = (now: number) => {
      const dt = Math.min(0.05, Math.max(0.001, (now - last) / 1000));
      last = now;
      if (!reduced) {
        t += dt;
      }

      const cycle = t % 7.5;
      const targetP =
        previewMode === "polish"
          ? 1
          : previewMode === "speak"
            ? 0
            : cycle >= 3.8
              ? 1
              : 0;
      const ease = 1 - Math.exp(-dt * 6.5);
      polishVal = mix(polishVal, targetP, ease);

      const simVol =
        targetP > 0.5
          ? 0.25
          : 0.48 + 0.26 * Math.sin(t * 7.2) + 0.18 * Math.sin(t * 13.7);

      for (const preset of PRESETS) {
        const el = canvasRefs.current[preset.id];
        if (!el) continue;
        const ctx = el.getContext("2d");
        if (!ctx) continue;
        ctx.save();
        ctx.scale(2, 2);
        drawPreviewPill(ctx, preset, theme, t, polishVal, simVol);
        ctx.restore();
      }
      const heroEl = heroCanvasRef.current;
      if (heroEl) {
        const hctx = heroEl.getContext("2d");
        if (hctx) {
          hctx.save();
          hctx.scale(2, 2);
          drawPreviewPill(hctx, activePreset, theme, t, polishVal, simVol);
          hctx.restore();
        }
      }

      if (!reduced) {
        raf = window.requestAnimationFrame(frame);
      }
    };

    raf = window.requestAnimationFrame(frame);
    return () => window.cancelAnimationFrame(raf);
  }, [theme, previewMode, activePreset]);

  return (
    <SettingsGroup
      title="悬浮胶囊动效与外观"
      description="6 款零撞脸原生 CoreGraphics 矢量动效，配呼吸红点、实时计时与三款材质，选中后立即同步系统悬浮胶囊。"
      actions={
        <div className="flex flex-wrap items-center gap-2">
          <SegmentedControl
            size="sm"
            ariaLabel="预览状态"
            value={previewMode}
            onChange={(v) => setPreviewMode(v as PreviewMode)}
            options={[
              { value: "auto", label: "自动循环" },
              { value: "speak", label: "说话" },
              { value: "polish", label: "AI 润色" },
            ]}
          />
          <SegmentedControl
            size="sm"
            ariaLabel="胶囊外观主题"
            value={theme}
            onChange={(v) => onChangeTheme(v as CapsuleThemeId)}
            options={[
              { value: "light", label: "浅色毛玻璃" },
              { value: "outline", label: "纯白描边" },
              { value: "dark", label: "深邃石板" },
            ]}
          />
        </div>
      }
    >
      {/* Reference-style sky-wave desktop preview stage showing live anchor position & material */}
      <div className="border-b border-slate-100 p-4 pb-3">
        <div
          className={`relative flex h-[132px] w-full justify-center overflow-hidden rounded-[14px] bg-gradient-to-br from-[#E4EFFF] via-[#C6E0FF] to-[#E2EEFF] px-4 py-4 transition-all ${
            anchor === "notch" ? "items-start" : "items-end"
          }`}
        >
          <svg
            viewBox="0 0 1000 240"
            preserveAspectRatio="none"
            aria-hidden="true"
            className="pointer-events-none absolute inset-0 h-full w-full"
          >
            <defs>
              <linearGradient id="votypeStageWave" x1="0" y1="0" x2="0" y2="1">
                <stop stopColor="#ffffff" stopOpacity="0.6" />
                <stop offset="1" stopColor="#a2ccff" stopOpacity="0.16" />
              </linearGradient>
            </defs>
            <path
              d="M-20 185 Q210 96 445 168 T840 158 T1110 172 V280 H-20Z"
              fill="url(#votypeStageWave)"
            />
          </svg>
          <canvas
            ref={heroCanvasRef}
            width={440}
            height={128}
            className="relative z-10 h-[66px] w-[228px] transition-transform duration-200"
          />
          <span className="pointer-events-none absolute right-3 bottom-2 rounded-full bg-white/75 px-2 py-0.5 text-[10.5px] font-medium text-slate-600 backdrop-blur-xs">
            {activePreset.name} ·{" "}
            {anchor === "notch"
              ? "顶部刘海灵动岛"
              : anchor === "bottom_center"
                ? "屏幕底部居中"
                : "跟随鼠标位置"}
          </span>
        </div>
      </div>

      <div className="grid grid-cols-1 gap-3 p-4 sm:grid-cols-2 lg:grid-cols-3">
        {PRESETS.map((preset) => {
          const active = effect === preset.id;
          const swatch = theme === "dark" ? preset.darkB : preset.lightB;
          return (
            <button
              key={preset.id}
              type="button"
              onClick={() => onChangeEffect(preset.id)}
              className={`votype-press group flex flex-col rounded-xl border p-3 text-left transition-all ${
                active
                  ? "border-[#2563EB] bg-blue-50/35 ring-1 ring-[#2563EB]/20"
                  : "border-slate-200/85 bg-white hover:border-slate-300 hover:bg-slate-50/50"
              }`}
            >
              <div className="flex w-full items-center justify-between gap-2">
                <div className="flex items-center gap-1.5">
                  <span
                    className="h-2 w-2 rounded-full"
                    style={{ backgroundColor: swatch }}
                  />
                  <span className="text-[13px] font-semibold text-slate-900">
                    {preset.name}
                  </span>
                  <span className="rounded bg-slate-100 px-1.5 py-0.5 font-mono text-[10px] font-medium text-slate-500">
                    {preset.tag}
                  </span>
                </div>
                {active && (
                  <span className="inline-flex h-4 w-4 items-center justify-center rounded-full bg-[#2563EB] text-white">
                    <Check className="h-2.5 w-2.5" strokeWidth={3} />
                  </span>
                )}
              </div>

              <div
                className={`my-2.5 flex w-full items-center justify-center rounded-lg py-1.5 ${
                  theme === "dark" ? "bg-slate-100/80" : "bg-slate-50/90"
                }`}
              >
                <canvas
                  ref={(el) => {
                    canvasRefs.current[preset.id] = el;
                  }}
                  width={440}
                  height={128}
                  className="h-[54px] w-[186px]"
                />
              </div>

              <p className="text-[11.5px] leading-relaxed text-slate-500">
                {preset.desc}
              </p>
            </button>
          );
        })}
      </div>
      <div className="flex flex-wrap items-center justify-between gap-2 border-t border-slate-100 bg-slate-50/40 px-4 py-2.5">
        <div>
          <div className="text-[12.5px] font-medium text-slate-800">胶囊弹出位置</div>
          <p className="text-[11px] text-slate-500">
            支持跟随鼠标、屏幕底部居中或 MacBook 刘海下方灵动岛锚点（外接无刘海屏自动贴顶居中）
          </p>
        </div>
        <SegmentedControl
          size="sm"
          ariaLabel="胶囊弹出位置"
          value={anchor}
          onChange={(v) => onChangeAnchor(v as CapsuleAnchorId)}
          options={[
            { value: "cursor", label: "跟随鼠标" },
            { value: "bottom_center", label: "底部居中" },
            { value: "notch", label: "刘海灵动岛" },
          ]}
        />
      </div>
    </SettingsGroup>
  );
}
