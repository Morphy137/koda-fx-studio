// Small DOM actions shared by the interactive audio controls.

import type { Action } from "svelte/action";
import { cursorPosition, getCurrentWindow, LogicalPosition, PhysicalPosition } from "@tauri-apps/api/window";
import { backendMode } from "$lib/audio/backend";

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
   * Opt-in: keep cursor travel unbounded during drag without triggering WebView's pointer-lock
   * banner. Inside Tauri, hides/grabs/warps via window cursor APIs and restores position on end;
   * in a plain browser, falls back to pointer capture with hidden cursor.
   */
  lockPointer?: boolean;
  /** Called on a primary-button press. Return false to ignore it (no capture, no further callbacks). */
  ondown?: (event: PointerEvent) => boolean | void;
  onmove?: (move: DragMove) => void;
  onend?: (end: DragEnd) => void;
}

const NO_POINTER = -1;
const PRIMARY_BUTTON = 0;
const WARP_MARGIN_PX = 24;
const WARP_TOLERANCE_PX = 8;

type CursorRestorePos = LogicalPosition | PhysicalPosition;

/**
 * Pointer-capture drag, with optional Tauri window cursor lock for relative movement.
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
  let tauriDrag = false;
  let warpPending = false;
  let warpTargetX = 0;
  let warpTargetY = 0;
  let dragToken = 0;
  let restorePos: CursorRestorePos | null = null;
  let cursorChain: Promise<void> = Promise.resolve();
  let watchingWindow = false;
  let savedNodeCursor: string | null = null;
  let savedRootCursor: string | null = null;
  const move: DragMove = { x: 0, y: 0, dx: 0, dy: 0, totalX: 0, totalY: 0, event: undefined as never };

  function applyHiddenCursor() {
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

  function enqueueCursor(work: () => Promise<void>) {
    cursorChain = cursorChain.then(work, work).catch(() => {});
  }

  function snapshotRestorePosition(token: number, fallbackX: number, fallbackY: number) {
    restorePos = new LogicalPosition(fallbackX, fallbackY);
    const win = getCurrentWindow();
    void Promise.all([cursorPosition(), win.innerPosition()]).then(
      ([cursor, inner]) => {
        if (dragToken === token && pointerId !== NO_POINTER) {
          restorePos = new PhysicalPosition(cursor.x - inner.x, cursor.y - inner.y);
        }
      },
      () => {},
    );
  }

  function startTauriCursorLock(token: number) {
    tauriDrag = true;
    const win = getCurrentWindow();
    enqueueCursor(async () => {
      if (dragToken !== token || pointerId === NO_POINTER) return;
      await win.setCursorVisible(false).catch(() => {});
      if (dragToken !== token || pointerId === NO_POINTER) return;
      await win.setCursorGrab(true).catch(() => {});
    });
  }

  function releaseTauriCursorLock() {
    if (!tauriDrag) return;
    tauriDrag = false;
    warpPending = false;
    const target = restorePos;
    restorePos = null;
    const win = getCurrentWindow();
    enqueueCursor(async () => {
      await win.setCursorGrab(false).catch(() => {});
      if (target) await win.setCursorPosition(target).catch(() => {});
      await win.setCursorVisible(true).catch(() => {});
    });
  }

  function maybeWarpCursor(clientX: number, clientY: number, token: number) {
    if (warpPending) return;
    const width = window.innerWidth;
    const height = window.innerHeight;
    if (width <= WARP_MARGIN_PX * 3 || height <= WARP_MARGIN_PX * 3) return;
    const nearEdge =
      clientX <= WARP_MARGIN_PX ||
      clientX >= width - WARP_MARGIN_PX ||
      clientY <= WARP_MARGIN_PX ||
      clientY >= height - WARP_MARGIN_PX;
    if (!nearEdge) return;

    const minX = WARP_MARGIN_PX * 2;
    const maxX = Math.max(minX, width - minX);
    const minY = WARP_MARGIN_PX * 2;
    const maxY = Math.max(minY, height - minY);
    warpTargetX = Math.round(Math.min(maxX, Math.max(minX, startX)));
    warpTargetY = Math.round(Math.min(maxY, Math.max(minY, startY)));
    warpPending = true;

    const win = getCurrentWindow();
    enqueueCursor(async () => {
      if (dragToken !== token || pointerId === NO_POINTER) return;
      await win.setCursorPosition(new LogicalPosition(warpTargetX, warpTargetY)).catch(() => {
        if (dragToken === token) warpPending = false;
      });
    });
  }

  function startWindowWatchers() {
    if (watchingWindow) return;
    watchingWindow = true;
    window.addEventListener("blur", onWindowBlur);
    window.addEventListener("keydown", onWindowKeyDown);
  }

  function stopWindowWatchers() {
    if (!watchingWindow) return;
    watchingWindow = false;
    window.removeEventListener("blur", onWindowBlur);
    window.removeEventListener("keydown", onWindowKeyDown);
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
    tauriDrag = false;
    warpPending = false;
    const token = ++dragToken;
    if (options.lockPointer) {
      startWindowWatchers();
      if (backendMode === "tauri") snapshotRestorePosition(token, startX, startY);
    }
    node.setPointerCapture(event.pointerId);
  }

  function onPointerMove(event: PointerEvent) {
    if (event.pointerId !== pointerId) return;

    if (!moved) {
      move.totalX = event.clientX - startX;
      move.totalY = event.clientY - startY;
      if (Math.hypot(move.totalX, move.totalY) < (options.threshold ?? DEFAULT_DRAG_THRESHOLD_PX)) return;
      moved = true;
      if (options.lockPointer) {
        applyHiddenCursor();
        if (backendMode === "tauri") startTauriCursorLock(dragToken);
      }
      move.x = event.clientX;
      move.y = event.clientY;
      move.dx = event.clientX - lastX;
      move.dy = event.clientY - lastY;
      move.event = event;
      lastX = event.clientX;
      lastY = event.clientY;
      options.onmove?.(move);
      return;
    }

    if (tauriDrag) {
      if (
        warpPending &&
        Math.hypot(event.clientX - warpTargetX, event.clientY - warpTargetY) <= WARP_TOLERANCE_PX
      ) {
        lastX = event.clientX;
        lastY = event.clientY;
        warpPending = false;
        return;
      }
      const dx = event.clientX - lastX;
      const dy = event.clientY - lastY;
      lastX = event.clientX;
      lastY = event.clientY;
      move.dx = dx;
      move.dy = dy;
      move.totalX += dx;
      move.totalY += dy;
      move.x = event.clientX;
      move.y = event.clientY;
      move.event = event;
      options.onmove?.(move);
      maybeWarpCursor(event.clientX, event.clientY, dragToken);
      return;
    }

    move.totalX = event.clientX - startX;
    move.totalY = event.clientY - startY;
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
    pointerId = NO_POINTER;
    ++dragToken;
    restoreCursor();
    releaseTauriCursorLock();
    stopWindowWatchers();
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
    if (pointerId !== NO_POINTER) finish(null, true);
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
      if (pointerId !== NO_POINTER) {
        finish(null, true);
      } else {
        ++dragToken;
        restoreCursor();
        releaseTauriCursorLock();
      }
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
