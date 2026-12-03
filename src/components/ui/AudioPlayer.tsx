import { Box, Flex, IconButton, Slider, Text } from "@radix-ui/themes";
import { IconPlayerPause, IconPlayerPlay } from "@tabler/icons-react";
import React, {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useTranslation } from "react-i18next";

interface AudioPlayerProps {
  src: string;
  className?: string;
  autoPlay?: boolean;
  initialDuration?: number;
  onError?: () => void;
}

interface AudioPlayerGroupContextValue {
  requestPlayback: (stopFn: () => void) => void;
  releasePlayback: (stopFn: () => void) => void;
}

const AudioPlayerGroupContext =
  createContext<AudioPlayerGroupContextValue | null>(null);

/**
 * Wrap a list of AudioPlayers so that starting one pauses whichever
 * other player in the group is currently playing.
 */
export const AudioPlayerGroup: React.FC<React.PropsWithChildren> = ({
  children,
}) => {
  const activeStopRef = useRef<(() => void) | null>(null);
  const value = useMemo<AudioPlayerGroupContextValue>(
    () => ({
      requestPlayback: (stopFn) => {
        if (activeStopRef.current && activeStopRef.current !== stopFn) {
          activeStopRef.current();
        }
        activeStopRef.current = stopFn;
      },
      releasePlayback: (stopFn) => {
        if (activeStopRef.current === stopFn) {
          activeStopRef.current = null;
        }
      },
    }),
    [],
  );

  return (
    <AudioPlayerGroupContext.Provider value={value}>
      {children}
    </AudioPlayerGroupContext.Provider>
  );
};

// Global shared AudioContext to prevent exceeding maximum audio context count
let sharedAudioContext: AudioContext | null = null;
function getSharedAudioContext(): AudioContext {
  if (!sharedAudioContext || sharedAudioContext.state === "closed") {
    const AudioContextClass =
      window.AudioContext || (window as any).webkitAudioContext;
    sharedAudioContext = new AudioContextClass();
  }
  return sharedAudioContext;
}

export const AudioPlayer: React.FC<AudioPlayerProps> = ({
  src,
  className = "",
  autoPlay = false,
  initialDuration = 0,
  onError,
}) => {
  const { t } = useTranslation();
  const group = useContext(AudioPlayerGroupContext);

  const [isPlaying, setIsPlaying] = useState(false);
  const [duration, setDuration] = useState(initialDuration);
  const [currentTime, setCurrentTime] = useState(0);
  const [isReady, setIsReady] = useState(false);

  const isPlayingRef = useRef(false);
  isPlayingRef.current = isPlaying;

  const durationRef = useRef(duration);
  durationRef.current = duration;

  const currentTimeRef = useRef(currentTime);
  currentTimeRef.current = currentTime;

  const audioBufferRef = useRef<AudioBuffer | null>(null);
  const sourceNodeRef = useRef<AudioBufferSourceNode | null>(null);
  const startTimeRef = useRef<number>(0);
  const startOffsetRef = useRef<number>(0);
  const animationRef = useRef<number>();

  const stopPlayback = useCallback(() => {
    if (sourceNodeRef.current) {
      try {
        sourceNodeRef.current.onended = null;
        sourceNodeRef.current.stop();
      } catch (_) {}
      try {
        sourceNodeRef.current.disconnect();
      } catch (_) {}
      sourceNodeRef.current = null;
    }
    setIsPlaying(false);
    if (animationRef.current) {
      cancelAnimationFrame(animationRef.current);
      animationRef.current = undefined;
    }
  }, []);

  const tick = useCallback(() => {
    if (!isPlayingRef.current) return;
    const ctx = getSharedAudioContext();
    const elapsed = ctx.currentTime - startTimeRef.current;
    const current = startOffsetRef.current + elapsed;
    const maxDur = durationRef.current;

    if (maxDur > 0 && current >= maxDur) {
      setCurrentTime(maxDur);
      stopPlayback();
      startOffsetRef.current = 0;
    } else {
      setCurrentTime(current);
      animationRef.current = requestAnimationFrame(tick);
    }
  }, [stopPlayback]);

  const startPlaying = useCallback(
    async (offset: number) => {
      const buffer = audioBufferRef.current;
      if (!buffer) return;

      const ctx = getSharedAudioContext();
      if (ctx.state === "suspended") {
        await ctx.resume();
      }

      // Stop any existing node
      if (sourceNodeRef.current) {
        try {
          sourceNodeRef.current.onended = null;
          sourceNodeRef.current.stop();
          sourceNodeRef.current.disconnect();
        } catch (_) {}
        sourceNodeRef.current = null;
      }

      // Notify group to pause others
      group?.requestPlayback(stopPlayback);

      const source = ctx.createBufferSource();
      source.buffer = buffer;

      const gain = ctx.createGain();
      gain.gain.value = 1.0;
      source.connect(gain);
      gain.connect(ctx.destination);

      const clampedOffset = Math.max(0, Math.min(offset, buffer.duration));
      startOffsetRef.current = clampedOffset;
      startTimeRef.current = ctx.currentTime;

      source.onended = () => {
        if (isPlayingRef.current) {
          const runElapsed = ctx.currentTime - startTimeRef.current;
          if (clampedOffset + runElapsed >= buffer.duration - 0.08) {
            stopPlayback();
            setCurrentTime(buffer.duration);
            startOffsetRef.current = 0;
          }
        }
      };

      try {
        source.start(0, clampedOffset);
        sourceNodeRef.current = source;
        setIsPlaying(true);
        animationRef.current = requestAnimationFrame(tick);
      } catch (err) {
        console.error("[AudioPlayer] source.start failed:", err);
        stopPlayback();
      }
    },
    [group, stopPlayback, tick],
  );

  // Decode audio data whenever src changes
  useEffect(() => {
    let cancelled = false;
    stopPlayback();
    setIsReady(false);
    startOffsetRef.current = 0;
    setCurrentTime(0);

    const loadAndDecode = async () => {
      try {
        const response = await fetch(src);
        const arrayBuffer = await response.arrayBuffer();
        if (cancelled) return;

        const ctx = getSharedAudioContext();
        // slice(0) to prevent detached ArrayBuffer issues
        const decoded = await ctx.decodeAudioData(arrayBuffer.slice(0));
        if (cancelled) return;

        audioBufferRef.current = decoded;
        setDuration(decoded.duration);
        setIsReady(true);

        if (autoPlay) {
          startPlaying(0);
        }
      } catch (err) {
        console.error(
          "[AudioPlayer] Web Audio decode failed:",
          err,
          "src:",
          src,
        );
        if (!cancelled) {
          onError?.();
        }
      }
    };

    loadAndDecode();

    return () => {
      cancelled = true;
      stopPlayback();
      group?.releasePlayback(stopPlayback);
    };
  }, [src, autoPlay, group, onError, startPlaying, stopPlayback]);

  // Clean up on component unmount
  useEffect(() => {
    return () => {
      stopPlayback();
    };
  }, [stopPlayback]);

  const togglePlay = async () => {
    if (!audioBufferRef.current) return;

    if (isPlaying) {
      startOffsetRef.current = currentTimeRef.current;
      stopPlayback();
    } else {
      let offset = startOffsetRef.current;
      if (durationRef.current > 0 && offset >= durationRef.current - 0.05) {
        offset = 0;
        setCurrentTime(0);
      }
      await startPlaying(offset);
    }
  };

  const handleSeek = (values: number[]) => {
    const newTime = values[0];
    setCurrentTime(newTime);
    startOffsetRef.current = newTime;
    if (isPlayingRef.current) {
      startPlaying(newTime);
    }
  };

  const formatTime = (time: number): string => {
    if (!isFinite(time)) return "0:00";
    const minutes = Math.floor(time / 60);
    const seconds = Math.floor(time % 60);
    return `${minutes}:${seconds.toString().padStart(2, "0")}`;
  };

  return (
    <Flex align="center" gap="3" className={className}>
      <IconButton
        size="1"
        variant="ghost"
        onClick={togglePlay}
        disabled={!isReady}
        className="transition-colors cursor-pointer text-text hover:text-logo-primary"
        aria-label={isPlaying ? "Pause" : "Play"}
      >
        {isPlaying ? (
          <IconPlayerPause width={20} height={20} />
        ) : (
          <IconPlayerPlay
            width={20}
            height={20}
            className={!isReady ? "opacity-40" : ""}
          />
        )}
      </IconButton>

      <Flex align="center" gap="2" flexGrow="1">
        <Text size="1" color="gray" className="tabular-nums">
          {formatTime(currentTime)}
        </Text>

        <Box flexGrow="1" position="relative">
          <Slider
            aria-label={t("common.playbackPosition")}
            value={[currentTime]}
            onValueChange={handleSeek}
            min={0}
            max={duration || 0}
            step={0.01}
            disabled={!isReady || duration <= 0}
            className="w-full"
          />
        </Box>

        <Text size="1" color="gray" className="tabular-nums">
          {formatTime(duration)}
        </Text>
      </Flex>
    </Flex>
  );
};
