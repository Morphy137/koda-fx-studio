// Small DOM actions shared by the interactive audio controls.

import type { Action } from "svelte/action";

/** Pixels the pointer must travel before a press counts as a drag. */
export const DEFAULT_DRAG_THRESHOLD_PX = 3;

export interface DragMove {
  /** Pointer position. */
  x: number;
  y: number;
  /** Movement since the previous move (the first move reports everything since the press). */
  dx: number;
  dy: number;
  /** Movement since the press. */
  totalX: number;
  totalY: number;
  event: PointerEvent;
}

export interface DragEnd {
  /** Whether the pointer travelled past the threshold. */
  moved: boolean;
  /** True when the browser cancelled the gesture (or capture / pointer lock was lost). */
  cancelled: boolean;
  event: PointerEvent | null;
}

export interface PointerDragOptions {
  threshold?: number;
  /**
   * Opt-in: lock the pointer during the drag (`requestPointerLock`) so movement is
   * unbounded by screen edges. Falls back to capture-based drag with `cursor: none`
   * when pointer lock is unavailable or rejected before the drag begins.
   */
  lockPointer?: boolean;
  /** Called on a primary-button press. Return false to ignore it (no capture, no further callbacks). */
  ondown?: (event: PointerEvent) => boolean | void;
  onmove?: (move: DragMove) => void;
  onend?: (end: DragEnd) => void;
}

const NO_POINTER = -1;
const PRIMARY_BUTTON = 0;

type LockState = "none" | "pending" | "locked" | "fallback";

/**
 * Pointer-capture drag, with optional pointer-lock mode for relative movement.
 * Uses pointer events only (no HTML5 drag and drop), so it behaves identically in WebView2.
 * The `DragMove` object is reused between events.
 */
export const pointerDrag: Action<HTMLElement, PointerDragOptions> = (node, initial) => {
  let options = initial;
  let pointerId = NO_POINTER;
  let startX = 0;
  let startY = 0;
  let lastX = 0;
  let lastY = 0;
  let moved = false;
  let lockState: LockState = "none";
  let watchingLock = false;
  let watchingWindow = false;
  let savedNodeCursor: string | null = null;
  let savedRootCursor: string | null = null;
  const move: DragMove = { x: 0, y: 0, dx: 0, dy: 0, totalX: 0, totalY: 0, event: undefined as never };

  function applyFallbackCursor() {
    if (savedNodeCursor === null) {
      savedNodeCursor = node.style.cursor;
      node.style.cursor = "none";
    }
    if (savedRootCursor === null) {
      savedRootCursor = document.documentElement.style.cursor;
      document.documentElement.style.cursor = "none";
    }
  }

  function restoreCursor() {
    if (savedNodeCursor !== null) {
      node.style.cursor = savedNodeCursor;
      savedNodeCursor = null;
    }
    if (savedRootCursor !== null) {
      document.documentElement.style.cursor = savedRootCursor;
      savedRootCursor = null;
    }
  }

  function exitLock() {
    if (document.pointerLockElement === node) {
      try {
        document.exitPointerLock?.();
      } catch {
        // Ignore if the browser already exited pointer lock concurrently.
      }
    }
  }

  function startLockWatchers() {
    if (watchingLock) return;
    watchingLock = true;
    document.addEventListener("pointerlockchange", onPointerLockChange);
    document.addEventListener("pointerlockerror", onPointerLockError);
  }

  function startWindowWatchers() {
    if (watchingWindow) return;
    watchingWindow = true;
    window.addEventListener("blur", onWindowBlur);
    window.addEventListener("keydown", onWindowKeyDown);
  }

  function stopLockWatchers() {
    if (!watchingLock) return;
    watchingLock = false;
    document.removeEventListener("pointerlockchange", onPointerLockChange);
    document.removeEventListener("pointerlockerror", onPointerLockError);
  }

  function stopWindowWatchers() {
    if (!watchingWindow) return;
    watchingWindow = false;
    window.removeEventListener("blur", onWindowBlur);
    window.removeEventListener("keydown", onWindowKeyDown);
  }

  function enterFallback() {
    if (pointerId === NO_POINTER || lockState !== "pending") return;
    lockState = "fallback";
    applyFallbackCursor();
  }

  function requestLock() {
    if (lockState !== "none") return;
    lockState = "pending";
    startLockWatchers();
    if (typeof node.requestPointerLock !== "function") {
      enterFallback();
      return;
    }
    try {
      const result: unknown = node.requestPointerLock();
      if (result && typeof (result as Promise<void>).then === "function") {
        (result as Promise<void>).then(
          () => {
            if (pointerId === NO_POINTER) {
              exitLock();
              stopLockWatchers();
            }
          },
          () => {
            if (pointerId === NO_POINTER) {
              stopLockWatchers();
              return;
            }
            enterFallback();
          },
        );
      }
    } catch {
      enterFallback();
    }
  }

  function onPointerLockChange() {
    const lockedToNode = document.pointerLockElement === node;
    if (pointerId === NO_POINTER) {
      if (lockedToNode) exitLock();
      stopLockWatchers();
      return;
    }
    if (lockedToNode) {
      lockState = "locked";
      restoreCursor();
      return;
    }
    if (lockState === "locked") {
      finish(null, true);
    }
  }

  function onPointerLockError() {
    if (pointerId === NO_POINTER) {
      stopLockWatchers();
      return;
    }
    if (lockState === "pending") {
      enterFallback();
    } else if (lockState === "locked") {
      finish(null, true);
    }
  }

  function onWindowBlur() {
    if (pointerId !== NO_POINTER) finish(null, true);
  }

  function onWindowKeyDown(event: KeyboardEvent) {
    if (event.key === "Escape" && pointerId !== NO_POINTER) {
      finish(null, true);
    }
  }

  function onPointerDown(event: PointerEvent) {
    if (pointerId !== NO_POINTER || event.button !== PRIMARY_BUTTON) return;
    if (options.ondown?.(event) === false) return;
    pointerId = event.pointerId;
    startX = lastX = event.clientX;
    startY = lastY = event.clientY;
    moved = false;
    lockState = "none";
    if (options.lockPointer) startWindowWatchers();
    node.setPointerCapture(event.pointerId);
  }

  function onPointerMove(event: PointerEvent) {
    if (event.pointerId !== pointerId) return;
    if (lockState === "locked" && document.pointerLockElement === node) {
      const dx = event.movementX ?? 0;
      const dy = event.movementY ?? 0;
      move.dx = dx;
      move.dy = dy;
      move.totalX += dx;
      move.totalY += dy;
      move.x = event.clientX;
      move.y = event.clientY;
      move.event = event;
      options.onmove?.(move);
      return;
    }

    move.totalX = event.clientX - startX;
    move.totalY = event.clientY - startY;
    if (!moved) {
      if (Math.hypot(move.totalX, move.totalY) < (options.threshold ?? DEFAULT_DRAG_THRESHOLD_PX)) return;
      moved = true;
      if (options.lockPointer) requestLock();
    }
    move.x = event.clientX;
    move.y = event.clientY;
    move.dx = event.clientX - lastX;
    move.dy = event.clientY - lastY;
    move.event = event;
    lastX = event.clientX;
    lastY = event.clientY;
    options.onmove?.(move);
  }

  function finish(event: PointerEvent | null, cancelled: boolean) {
    if (pointerId === NO_POINTER) return;
    const id = pointerId;
    const wasPending = lockState === "pending";
    pointerId = NO_POINTER;
    lockState = "none";
    restoreCursor();
    exitLock();
    stopWindowWatchers();
    if (!wasPending) stopLockWatchers();
    if (node.hasPointerCapture(id)) node.releasePointerCapture(id);
    options.onend?.({ moved, cancelled, event });
  }

  const onPointerUp = (event: PointerEvent) => {
    if (event.pointerId === pointerId) finish(event, false);
  };
  const onPointerCancel = (event: PointerEvent) => {
    if (event.pointerId === pointerId) finish(event, true);
  };
  const onLostCapture = () => {
    // Entering pointer lock may drop capture; keep the gesture alive while locked or locking.
    if (lockState === "locked" || lockState === "pending") return;
    finish(null, true);
  };

  node.addEventListener("pointerdown", onPointerDown);
  node.addEventListener("pointermove", onPointerMove);
  node.addEventListener("pointerup", onPointerUp);
  node.addEventListener("pointercancel", onPointerCancel);
  node.addEventListener("lostpointercapture", onLostCapture);

  return {
    update(next) {
      options = next;
    },
    destroy() {
      if (options.lockPointer && pointerId !== NO_POINTER) {
        finish(null, true);
      } else {
        restoreCursor();
        exitLock();
      }
      stopLockWatchers();
      stopWindowWatchers();
      node.removeEventListener("pointerdown", onPointerDown);
      node.removeEventListener("pointermove", onPointerMove);
      node.removeEventListener("pointerup", onPointerUp);
      node.removeEventListener("pointercancel", onPointerCancel);
      node.removeEventListener("lostpointercapture", onLostCapture);
    },
  };
};

/** Wheel listener that is allowed to call preventDefault (Svelte's `onwheel` is passive). */
export const nonPassiveWheel: Action<HTMLElement, (event: WheelEvent) => void> = (node, initial) => {
  let handler = initial;
  const listener = (event: WheelEvent) => handler(event);
  node.addEventListener("wheel", listener, { passive: false });
  return {
    update(next) {
      handler = next;
    },
    destroy() {
      node.removeEventListener("wheel", listener);
    },
  };
};

const WHEEL_NOTCH_PIXELS = 100;
const WHEEL_LINE_PIXELS = 33;

/** Wheel movement in notches (positive = wheel up), whatever the delta mode. */
export function wheelNotches(event: WheelEvent): number {
  const delta = event.deltaY !== 0 ? event.deltaY : event.deltaX;
  const pixels = event.deltaMode === WheelEvent.DOM_DELTA_LINE ? delta * WHEEL_LINE_PIXELS : delta;
  return -pixels / WHEEL_NOTCH_PIXELS;
}
