import { useEffect, useMemo, useRef, useState } from "react";
import { Pause, Play } from "lucide-react";

const BAR_COUNT = 54;
const RATES = [0.75, 1, 1.25, 1.5, 2] as const;

function formatAudioTime(sec: number): string {
  if (!Number.isFinite(sec) || sec < 0) return "00:00";
  const whole = Math.floor(sec);
  const m = Math.floor(whole / 60);
  const s = whole % 60;
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

function synthesizeFallbackPeaks(seed: string): number[] {
  let h = 2166136261;
  for (let i = 0; i < seed.length; i++) {
    h ^= seed.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return Array.from({ length: BAR_COUNT }, (_, i) => {
    const t = i / (BAR_COUNT - 1);
    const envelope = Math.sin(t * Math.PI);
    const wave =
      0.5 +
      0.28 * Math.sin(i * 0.72 + (h & 7)) +
      0.22 * Math.cos(i * 1.41 + ((h >> 3) & 7));
    return Math.max(0.18, Math.min(0.96, 0.18 + envelope * 0.76 * wave));
  });
}

/**
 * Bar-style audio waveform player:
 * - Unheard track rendered as soft light-gray rounded bars; heard region sweeps in accent color.
 * - Hover reveals hairline cursor & floating timestamp preview pill.
 * - Supports click/drag scrub, 0.75×..2× speed cycling, and keyboard ←/→ (±0.5s / Shift ±1s).
 */
export function WaveformPlayer({
  src,
  seedKey = "default",
  compact = false,
}: {
  src: string;
  seedKey?: string;
  compact?: boolean;
}) {
  const audioRef = useRef<HTMLAudioElement | null>(null);
  const trackRef = useRef<HTMLDivElement | null>(null);
  const [playing, setPlaying] = useState(false);
  const [currentTime, setCurrentTime] = useState(0);
  const [duration, setDuration] = useState(0);
  const [rateIdx, setRateIdx] = useState(1); // 1× default
  const [hoverFrac, setHoverFrac] = useState<number | null>(null);
  const [peaks, setPeaks] = useState<number[]>(() =>
    synthesizeFallbackPeaks(seedKey)
  );

  useEffect(() => {
    setPlaying(false);
    setCurrentTime(0);
    setDuration(0);
    setPeaks(synthesizeFallbackPeaks(seedKey));

    let cancelled = false;
    const AudioCtx =
      typeof window !== "undefined"
        ? window.AudioContext ||
          (window as unknown as { webkitAudioContext?: typeof AudioContext })
            .webkitAudioContext
        : undefined;
    if (!AudioCtx || !src) return;

    void fetch(src)
      .then((res) => res.arrayBuffer())
      .then((buf) => {
        const ctx = new AudioCtx();
        return ctx.decodeAudioData(buf).finally(() => {
          void ctx.close().catch(() => {});
        });
      })
      .then((audioBuf) => {
        if (cancelled) return;
        const data = audioBuf.getChannelData(0);
        const step = Math.max(1, Math.floor(data.length / BAR_COUNT));
        const raw: number[] = [];
        let maxPeak = 0.001;
        for (let i = 0; i < BAR_COUNT; i++) {
          let sumSq = 0;
          const start = i * step;
          const end = Math.min(data.length, start + step);
          for (let j = start; j < end; j++) {
            const v = data[j];
            sumSq += v * v;
          }
          const rms = Math.sqrt(sumSq / Math.max(1, end - start));
          raw.push(rms);
          if (rms > maxPeak) maxPeak = rms;
        }
        setPeaks(
          raw.map((v) =>
            Math.max(0.16, Math.min(0.96, Math.pow(v / maxPeak, 0.72)))
          )
        );
      })
      .catch(() => {
        // Fallback deterministic envelope already in place
      });

    return () => {
      cancelled = true;
    };
  }, [src, seedKey]);

  const rate = RATES[rateIdx];
  const playedPct = useMemo(() => {
    if (!duration || duration <= 0) return 0;
    return Math.max(0, Math.min(100, (currentTime / duration) * 100));
  }, [currentTime, duration]);

  const togglePlay = () => {
    const el = audioRef.current;
    if (!el) return;
    if (el.paused) {
      el.playbackRate = rate;
      void el.play().catch(() => {});
    } else {
      el.pause();
    }
  };

  const seekToFraction = (frac: number) => {
    const el = audioRef.current;
    if (!el || !duration) return;
    const next = Math.max(0, Math.min(duration, frac * duration));
    el.currentTime = next;
    setCurrentTime(next);
  };

  const cycleRate = () => {
    const nextIdx = (rateIdx + 1) % RATES.length;
    setRateIdx(nextIdx);
    if (audioRef.current) {
      audioRef.current.playbackRate = RATES[nextIdx];
    }
  };

  const handleTrackPointer = (clientX: number) => {
    const rect = trackRef.current?.getBoundingClientRect();
    if (!rect || rect.width <= 0) return 0;
    return Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
  };

  const handleKeyDown = (e: React.KeyboardEvent) => {
    const el = audioRef.current;
    if (!el) return;
    if (e.key === " " || e.key === "Enter") {
      e.preventDefault();
      togglePlay();
      return;
    }
    if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      e.preventDefault();
      const step = e.shiftKey ? 1.0 : 0.5;
      const delta = e.key === "ArrowRight" ? step : -step;
      const next = Math.max(
        0,
        Math.min(duration || 0, (el.currentTime || 0) + delta)
      );
      el.currentTime = next;
      setCurrentTime(next);
    }
  };

  const hoverTimeLabel =
    hoverFrac !== null && duration > 0
      ? formatAudioTime(hoverFrac * duration)
      : null;

  return (
    <div
      className={`flex items-center gap-2.5 rounded-xl border border-slate-200/80 bg-[var(--bg-subtle)]/90 select-none ${
        compact ? "px-2.5 py-1.5" : "px-3 py-2"
      }`}
    >
      <audio
        ref={audioRef}
        src={src}
        preload="metadata"
        onPlay={() => setPlaying(true)}
        onPause={() => setPlaying(false)}
        onEnded={() => setPlaying(false)}
        onLoadedMetadata={(e) =>
          setDuration(e.currentTarget.duration || 0)
        }
        onTimeUpdate={(e) => setCurrentTime(e.currentTarget.currentTime || 0)}
      />

      <button
        type="button"
        onClick={togglePlay}
        aria-label={playing ? "暂停回放" : "播放原录音"}
        className={`votype-press flex shrink-0 cursor-pointer items-center justify-center rounded-full bg-[var(--accent)] text-white shadow-[0_1.5px_4px_rgba(35,93,226,0.28)] hover:bg-[var(--accent-hover)] ${
          compact ? "h-7 w-7" : "h-8 w-8"
        }`}
      >
        {playing ? (
          <Pause className="h-3.5 w-3.5 fill-current" strokeWidth={2} />
        ) : (
          <Play className="ml-0.5 h-3.5 w-3.5 fill-current" strokeWidth={2} />
        )}
      </button>

      {/* Interactive bar waveform: soft light-gray base bars / accent-filled played bars + hover peek */}
      <div
        ref={trackRef}
        role="slider"
        tabIndex={0}
        aria-label="原录音波形进度条（方向键微调 0.5 秒）"
        aria-valuemin={0}
        aria-valuemax={Math.round(duration || 0)}
        aria-valuenow={Math.round(currentTime)}
        onKeyDown={handleKeyDown}
        onClick={(e) => seekToFraction(handleTrackPointer(e.clientX))}
        onMouseMove={(e) => setHoverFrac(handleTrackPointer(e.clientX))}
        onMouseLeave={() => setHoverFrac(null)}
        className={`relative min-w-0 flex-1 cursor-pointer rounded-md focus-visible:outline-2 focus-visible:outline-[var(--accent)] ${
          compact ? "h-7" : "h-9"
        }`}
      >
        {/* Hover time peek pill & vertical hairline */}
        {hoverFrac !== null && hoverTimeLabel && (
          <>
            <span
              aria-hidden="true"
              style={{
                left: `clamp(22px, ${(hoverFrac * 100).toFixed(2)}%, calc(100% - 22px))`,
              }}
              className="pointer-events-none absolute -top-6 z-20 -translate-x-1/2 rounded-md bg-slate-900 px-1.5 py-0.5 font-mono text-[10px] font-medium tabular-nums text-white shadow-sm"
            >
              {hoverTimeLabel}
            </span>
            <span
              aria-hidden="true"
              style={{ left: `${(hoverFrac * 100).toFixed(2)}%` }}
              className="pointer-events-none absolute top-0.5 bottom-0.5 z-10 w-px bg-slate-500/45"
            />
          </>
        )}

        {/* Base unheard layer: soft light-gray vertical bars */}
        <svg
          viewBox={`0 0 ${BAR_COUNT * 4} 32`}
          preserveAspectRatio="none"
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 h-full w-full text-slate-300/90"
        >
          {peaks.map((amp, i) => {
            const x = i * 4 + 1.1;
            const h = Math.max(5, amp * 26);
            return (
              <rect
                key={i}
                x={x}
                y={(32 - h) / 2}
                width="1.8"
                height={h}
                rx="0.9"
                fill="currentColor"
              />
            );
          })}
        </svg>

        {/* Heard layer: accent-colored vertical bars sweeping over base track */}
        <svg
          viewBox={`0 0 ${BAR_COUNT * 4} 32`}
          preserveAspectRatio="none"
          aria-hidden="true"
          style={{
            clipPath: `inset(0 ${(100 - playedPct).toFixed(2)}% 0 0)`,
          }}
          className="pointer-events-none absolute inset-0 h-full w-full text-[var(--accent)]"
        >
          {peaks.map((amp, i) => {
            const x = i * 4 + 1.1;
            const h = Math.max(5, amp * 26);
            return (
              <rect
                key={i}
                x={x}
                y={(32 - h) / 2}
                width="1.8"
                height={h}
                rx="0.9"
                fill="currentColor"
              />
            );
          })}
        </svg>

        {/* Playhead hairline */}
        {playedPct > 0.2 && (
          <span
            aria-hidden="true"
            style={{ left: `${playedPct.toFixed(2)}%` }}
            className="pointer-events-none absolute top-0.5 bottom-0.5 w-[1.5px] -translate-x-1/2 rounded-full bg-[var(--accent-hover)]"
          />
        )}
      </div>

      {/* Tabular elapsed / total */}
      <span className="shrink-0 font-mono text-[11px] tabular-nums text-slate-500">
        <span className="font-semibold text-[var(--accent)]">
          {formatAudioTime(currentTime)}
        </span>
        <span className="mx-0.5 text-slate-300">/</span>
        <span>{formatAudioTime(duration)}</span>
      </span>

      {/* Speed pill */}
      <button
        type="button"
        onClick={cycleRate}
        title="切换回放倍速"
        className="votype-press shrink-0 cursor-pointer rounded-md border border-slate-200/90 bg-white px-1.5 py-0.5 font-mono text-[10.5px] font-semibold tabular-nums text-slate-600 hover:border-slate-300 hover:text-slate-900"
      >
        {rate}×
      </button>
    </div>
  );
}
