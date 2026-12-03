export const NOTICE_HIT_PADDING_PX = 4;
export const NOTICE_POLL_INTERVAL_MS = 100;
export const NOTICE_AUTO_DISMISS_MS = 4000;

export interface Point2D {
  x: number;
  y: number;
}

export interface RectBounds {
  left: number;
  right: number;
  top: number;
  bottom: number;
  width: number;
  height: number;
}

/**
 * Converts a global physical cursor position and window inner physical position
 * into WebView-relative logical CSS coordinates.
 */
export function toWebviewLogicalPoint(
  cursorPhysical: Point2D,
  windowPhysical: Point2D,
  scaleFactor: number,
): Point2D {
  const safeScale =
    Number.isFinite(scaleFactor) && scaleFactor > 0 ? scaleFactor : 1;
  return {
    x: (cursorPhysical.x - windowPhysical.x) / safeScale,
    y: (cursorPhysical.y - windowPhysical.y) / safeScale,
  };
}

/**
 * Checks whether a WebView-relative logical point falls within the given
 * bounding box expanded uniformly by `paddingPx`.
 */
export function isPointInsideRectWithPadding(
  point: Point2D,
  rect: RectBounds | null | undefined,
  paddingPx: number = NOTICE_HIT_PADDING_PX,
): boolean {
  if (!rect || rect.width <= 0 || rect.height <= 0) {
    return false;
  }
  return (
    point.x >= rect.left - paddingPx &&
    point.x <= rect.right + paddingPx &&
    point.y >= rect.top - paddingPx &&
    point.y <= rect.bottom + paddingPx
  );
}

export interface NoticeHitTestDeps {
  getCursorPosition: () => Promise<Point2D>;
  getWindowPosition: () => Promise<Point2D>;
  getScaleFactor: () => Promise<number>;
  getCardRect: () => RectBounds | null;
  setIgnoreCursorEvents: (ignore: boolean) => Promise<void>;
  onHoverChange: (hovered: boolean) => void;
  shouldRestoreIgnoreOnStop?: () => boolean;
  paddingPx?: number;
  intervalMs?: number;
  setIntervalFn?: (
    handler: () => void,
    timeout: number,
  ) => ReturnType<typeof setInterval>;
  clearIntervalFn?: (id: ReturnType<typeof setInterval>) => void;
}

export interface NoticeHitTestController {
  start: () => void;
  stop: () => Promise<void>;
  pollOnce: () => Promise<void>;
  syncNativeIgnoreState: (nativeIgnoring?: boolean) => void;
  isIgnoringCursor: () => boolean;
}

/**
 * Coordinates 100ms dynamic cursor pass-through for the notice card.
 * Keeps the transparent area around the card click-through by flipping
 * `setIgnoreCursorEvents` only when the cursor crosses the card's padded
 * hitbox, and always restores click-through when stopped.
 */
export function createNoticeHitTestController(
  deps: NoticeHitTestDeps,
): NoticeHitTestController {
  const paddingPx = deps.paddingPx ?? NOTICE_HIT_PADDING_PX;
  const intervalMs = deps.intervalMs ?? NOTICE_POLL_INTERVAL_MS;
  const setIntervalFn =
    deps.setIntervalFn ??
    ((handler, timeout) => globalThis.setInterval(handler, timeout));
  const clearIntervalFn =
    deps.clearIntervalFn ?? ((id) => globalThis.clearInterval(id));
  const shouldRestoreIgnoreOnStop =
    deps.shouldRestoreIgnoreOnStop ?? (() => true);

  let ignoringCursor = true;
  let lastHovered = false;
  let inFlight = false;
  let pendingRepoll = false;
  let stopped = false;
  let timerId: ReturnType<typeof setInterval> | null = null;

  const setHovered = (nextHovered: boolean) => {
    if (lastHovered !== nextHovered) {
      lastHovered = nextHovered;
      deps.onHoverChange(nextHovered);
    }
  };

  const pollOnce = async () => {
    if (stopped || inFlight) {
      return;
    }
    inFlight = true;
    try {
      const [cursorPos, windowPos, scaleFactor] = await Promise.all([
        deps.getCursorPosition(),
        deps.getWindowPosition(),
        deps.getScaleFactor(),
      ]);

      if (stopped) {
        return;
      }

      const logicalPoint = toWebviewLogicalPoint(
        cursorPos,
        windowPos,
        scaleFactor,
      );
      const inside = isPointInsideRectWithPadding(
        logicalPoint,
        deps.getCardRect(),
        paddingPx,
      );

      setHovered(inside);

      const nextIgnore = !inside;
      if (nextIgnore !== ignoringCursor) {
        const prevIgnore = ignoringCursor;
        ignoringCursor = nextIgnore;
        try {
          await deps.setIgnoreCursorEvents(nextIgnore);
        } catch {
          if (!stopped) {
            ignoringCursor = prevIgnore;
          }
        }
      }
    } catch {
      // Ignore transient platform/window API errors during polling.
    } finally {
      inFlight = false;
      if (!stopped && pendingRepoll) {
        pendingRepoll = false;
        void pollOnce();
      }
    }
  };

  const syncNativeIgnoreState = (nativeIgnoring: boolean = true) => {
    if (stopped) {
      return;
    }
    ignoringCursor = nativeIgnoring;
    if (inFlight) {
      pendingRepoll = true;
      return;
    }
    void pollOnce();
  };

  const start = () => {
    if (stopped || timerId !== null) {
      return;
    }
    void pollOnce();
    timerId = setIntervalFn(() => {
      void pollOnce();
    }, intervalMs);
  };

  const stop = async () => {
    if (stopped) {
      return;
    }
    stopped = true;
    pendingRepoll = false;
    if (timerId !== null) {
      clearIntervalFn(timerId);
      timerId = null;
    }
    setHovered(false);

    if (shouldRestoreIgnoreOnStop()) {
      const needsRestore = !ignoringCursor;
      ignoringCursor = true;
      if (needsRestore) {
        try {
          await deps.setIgnoreCursorEvents(true);
        } catch {
          // Best-effort cleanup on unmount/hide.
        }
      }
    }
  };

  return {
    start,
    stop,
    pollOnce,
    syncNativeIgnoreState,
    isIgnoringCursor: () => ignoringCursor,
  };
}
