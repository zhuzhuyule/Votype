import assert from "node:assert/strict";
import {
  createNoticeHitTestController,
  isPointInsideRectWithPadding,
  NOTICE_AUTO_DISMISS_MS,
  NOTICE_HIT_PADDING_PX,
  NOTICE_POLL_INTERVAL_MS,
  toWebviewLogicalPoint,
  type Point2D,
  type RectBounds,
} from "./noticeHitTest";

async function runTests() {
  // 1. Constants check
  assert.equal(NOTICE_HIT_PADDING_PX, 4);
  assert.equal(NOTICE_POLL_INTERVAL_MS, 100);
  assert.equal(NOTICE_AUTO_DISMISS_MS, 4000);

  // 2. Physical -> WebView logical coordinate conversion
  assert.deepEqual(
    toWebviewLogicalPoint({ x: 1540, y: 500 }, { x: 1000, y: 200 }, 2),
    { x: 270, y: 150 },
  );
  assert.deepEqual(
    toWebviewLogicalPoint({ x: 450, y: 300 }, { x: 150, y: 150 }, 1.5),
    { x: 200, y: 100 },
  );
  assert.deepEqual(
    toWebviewLogicalPoint({ x: 120, y: 80 }, { x: 100, y: 50 }, 0),
    { x: 20, y: 30 },
  );

  // 3. Padded hitbox checks (default 4px)
  const cardRect: RectBounds = {
    left: 166,
    right: 374,
    top: 132,
    bottom: 168,
    width: 208,
    height: 36,
  };
  assert.equal(
    isPointInsideRectWithPadding({ x: 270, y: 150 }, cardRect),
    true,
  );
  assert.equal(
    isPointInsideRectWithPadding({ x: 162, y: 128 }, cardRect),
    true,
  );
  assert.equal(
    isPointInsideRectWithPadding({ x: 378, y: 172 }, cardRect),
    true,
  );
  assert.equal(
    isPointInsideRectWithPadding({ x: 161.9, y: 150 }, cardRect),
    false,
  );
  assert.equal(
    isPointInsideRectWithPadding({ x: 270, y: 172.1 }, cardRect),
    false,
  );
  assert.equal(
    isPointInsideRectWithPadding(
      { x: 0, y: 0 },
      { left: 0, right: 0, top: 0, bottom: 0, width: 0, height: 0 },
    ),
    false,
  );
  assert.equal(isPointInsideRectWithPadding({ x: 270, y: 150 }, null), false);

  // 4. Boolean lock `ignoringCursor` flips only on state transitions & drives hoverPaused
  {
    let cursor: Point2D = { x: 1000, y: 200 }; // logical (0, 0) -> outside
    const windowPos: Point2D = { x: 1000, y: 200 };
    const ignoreCalls: boolean[] = [];
    const hoverEvents: boolean[] = [];

    const controller = createNoticeHitTestController({
      getCursorPosition: async () => cursor,
      getWindowPosition: async () => windowPos,
      getScaleFactor: async () => 2,
      getCardRect: () => cardRect,
      setIgnoreCursorEvents: async (ignore) => {
        ignoreCalls.push(ignore);
      },
      onHoverChange: (hovered) => {
        hoverEvents.push(hovered);
      },
    });

    // Outside repeatedly: stays click-through, no redundant IPC calls
    await controller.pollOnce();
    await controller.pollOnce();
    assert.deepEqual(ignoreCalls, []);
    assert.deepEqual(hoverEvents, []);
    assert.equal(controller.isIgnoringCursor(), true);

    // Move inside 4px padded zone: flips once to interactive + hover paused
    cursor = { x: 1000 + 162 * 2, y: 200 + 150 * 2 };
    await controller.pollOnce();
    await controller.pollOnce();
    assert.deepEqual(ignoreCalls, [false]);
    assert.deepEqual(hoverEvents, [true]);
    assert.equal(controller.isIgnoringCursor(), false);

    // Move outside padded zone: flips once back to click-through + hover resumed
    cursor = { x: 1000 + 160 * 2, y: 200 + 150 * 2 };
    await controller.pollOnce();
    await controller.pollOnce();
    assert.deepEqual(ignoreCalls, [false, true]);
    assert.deepEqual(hoverEvents, [true, false]);
    assert.equal(controller.isIgnoringCursor(), true);

    // Stop while already ignoring: no extra IPC call
    await controller.stop();
    assert.deepEqual(ignoreCalls, [false, true]);
  }

  // 5. Stop while hovering restores click-through and clears hover
  {
    const ignoreCalls: boolean[] = [];
    const hoverEvents: boolean[] = [];

    const controller = createNoticeHitTestController({
      getCursorPosition: async () => ({ x: 1540, y: 500 }),
      getWindowPosition: async () => ({ x: 1000, y: 200 }),
      getScaleFactor: async () => 2,
      getCardRect: () => cardRect,
      setIgnoreCursorEvents: async (ignore) => {
        ignoreCalls.push(ignore);
      },
      onHoverChange: (hovered) => {
        hoverEvents.push(hovered);
      },
    });

    await controller.pollOnce();
    assert.deepEqual(ignoreCalls, [false]);
    assert.deepEqual(hoverEvents, [true]);

    await controller.stop();
    assert.deepEqual(ignoreCalls, [false, true]);
    assert.deepEqual(hoverEvents, [true, false]);
    assert.equal(controller.isIgnoringCursor(), true);
  }

  // 6. Race condition: stop() called while pollOnce() IPC is still pending
  {
    let resolveCursor!: (pos: Point2D) => void;
    const cursorPromise = new Promise<Point2D>((resolve) => {
      resolveCursor = resolve;
    });
    const ignoreCalls: boolean[] = [];
    const hoverEvents: boolean[] = [];

    const controller = createNoticeHitTestController({
      getCursorPosition: () => cursorPromise,
      getWindowPosition: async () => ({ x: 1000, y: 200 }),
      getScaleFactor: async () => 2,
      getCardRect: () => cardRect,
      setIgnoreCursorEvents: async (ignore) => {
        ignoreCalls.push(ignore);
      },
      onHoverChange: (hovered) => {
        hoverEvents.push(hovered);
      },
    });

    const pendingPoll = controller.pollOnce();
    await controller.stop();
    resolveCursor({ x: 1540, y: 500 }); // inside card
    await pendingPoll;

    assert.deepEqual(ignoreCalls, []);
    assert.deepEqual(hoverEvents, []);
    assert.equal(controller.isIgnoringCursor(), true);
  }

  // 7. Preserves interactive state when another interactive overlay takes over
  {
    const ignoreCalls: boolean[] = [];

    const controller = createNoticeHitTestController({
      getCursorPosition: async () => ({ x: 1540, y: 500 }),
      getWindowPosition: async () => ({ x: 1000, y: 200 }),
      getScaleFactor: async () => 2,
      getCardRect: () => cardRect,
      setIgnoreCursorEvents: async (ignore) => {
        ignoreCalls.push(ignore);
      },
      onHoverChange: () => {},
      shouldRestoreIgnoreOnStop: () => false,
    });

    await controller.pollOnce();
    await controller.stop();
    assert.deepEqual(ignoreCalls, [false]);
  }

  // 8. Transient setIgnoreCursorEvents failure rolls back lock so next tick retries
  {
    let shouldFail = true;
    const ignoreCalls: boolean[] = [];

    const controller = createNoticeHitTestController({
      getCursorPosition: async () => ({ x: 1540, y: 500 }),
      getWindowPosition: async () => ({ x: 1000, y: 200 }),
      getScaleFactor: async () => 2,
      getCardRect: () => cardRect,
      setIgnoreCursorEvents: async (ignore) => {
        ignoreCalls.push(ignore);
        if (shouldFail) {
          shouldFail = false;
          throw new Error("transient failure");
        }
      },
      onHoverChange: () => {},
    });

    await controller.pollOnce();
    assert.equal(controller.isIgnoringCursor(), true);
    await controller.pollOnce();
    assert.equal(controller.isIgnoringCursor(), false);
    assert.deepEqual(ignoreCalls, [false, false]);
  }

  // 9. Back-to-back notice: syncNativeIgnoreState(true) re-enables interactivity
  //    when backend resets native window to click-through while cursor stays hovered
  {
    let activeRect: RectBounds = cardRect;
    const ignoreCalls: boolean[] = [];
    const hoverEvents: boolean[] = [];

    const controller = createNoticeHitTestController({
      getCursorPosition: async () => ({ x: 1540, y: 500 }), // logical (270, 150)
      getWindowPosition: async () => ({ x: 1000, y: 200 }),
      getScaleFactor: async () => 2,
      getCardRect: () => activeRect,
      setIgnoreCursorEvents: async (ignore) => {
        ignoreCalls.push(ignore);
      },
      onHoverChange: (hovered) => {
        hoverEvents.push(hovered);
      },
    });

    await controller.pollOnce();
    assert.deepEqual(ignoreCalls, [false]);
    assert.deepEqual(hoverEvents, [true]);
    assert.equal(controller.isIgnoringCursor(), false);

    // Second notice arrives: backend resets native window to click-through.
    // Cursor is still inside card -> must re-emit setIgnoreCursorEvents(false).
    controller.syncNativeIgnoreState(true);
    await new Promise((resolve) => setTimeout(resolve, 0));
    assert.deepEqual(ignoreCalls, [false, false]);
    assert.deepEqual(hoverEvents, [true]);
    assert.equal(controller.isIgnoringCursor(), false);

    // Third notice has a smaller/shifted rect that no longer contains cursor.
    // Backend already reset to click-through -> no redundant setIgnoreCursorEvents(true),
    // hover resumes (false).
    activeRect = {
      left: 10,
      right: 110,
      top: 10,
      bottom: 46,
      width: 100,
      height: 36,
    };
    controller.syncNativeIgnoreState(true);
    await new Promise((resolve) => setTimeout(resolve, 0));
    assert.deepEqual(ignoreCalls, [false, false]);
    assert.deepEqual(hoverEvents, [true, false]);
    assert.equal(controller.isIgnoringCursor(), true);
  }

  // 10. syncNativeIgnoreState(true) called during an in-flight poll schedules a repoll
  {
    let callCount = 0;
    let resolveFirstSetIgnore!: () => void;
    const ignoreCalls: boolean[] = [];

    const controller = createNoticeHitTestController({
      getCursorPosition: async () => ({ x: 1540, y: 500 }),
      getWindowPosition: async () => ({ x: 1000, y: 200 }),
      getScaleFactor: async () => 2,
      getCardRect: () => cardRect,
      setIgnoreCursorEvents: async (ignore) => {
        ignoreCalls.push(ignore);
        callCount += 1;
        if (callCount === 1) {
          await new Promise<void>((resolve) => {
            resolveFirstSetIgnore = resolve;
          });
        }
      },
      onHoverChange: () => {},
    });

    const firstPoll = controller.pollOnce();
    await new Promise((resolve) => setTimeout(resolve, 0));
    assert.deepEqual(ignoreCalls, [false]);

    // Backend resets native window while first setIgnoreCursorEvents is still in flight
    controller.syncNativeIgnoreState(true);
    resolveFirstSetIgnore();
    await firstPoll;
    await new Promise((resolve) => setTimeout(resolve, 0));

    assert.deepEqual(ignoreCalls, [false, false]);
    assert.equal(controller.isIgnoringCursor(), false);
  }

  console.log("noticeHitTest: all assertions passed");
}

await runTests();
