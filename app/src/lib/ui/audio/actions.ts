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
  /** True when the browser cancelled the gesture (or capture was lost). */
  cancelled: boolean;
  event: PointerEvent | null;
}

export interface PointerDragOptions {
  threshold?: number;
  /** Called on a primary-button press. Return false to ignore it (no capture, no further callbacks). */
  ondown?: (event: PointerEvent) => boolean | void;
  onmove?: (move: DragMove) => void;
  onend?: (end: DragEnd) => void;
}

const NO_POINTER = -1;
const PRIMARY_BUTTON = 0;

/**
 * Pointer-capture drag. Uses pointer events only (no HTML5 drag and drop), so it
 * behaves identically in WebView2. The `DragMove` object is reused between events.
 */
export const pointerDrag: Action<HTMLElement, PointerDragOptions> = (node, initial) => {
  let options = initial;
  let pointerId = NO_POINTER;
  let startX = 0;
  let startY = 0;
  let lastX = 0;
  let lastY = 0;
  let moved = false;
  const move: DragMove = { x: 0, y: 0, dx: 0, dy: 0, totalX: 0, totalY: 0, event: undefined as never };

  function onPointerDown(event: PointerEvent) {
    if (pointerId !== NO_POINTER || event.button !== PRIMARY_BUTTON) return;
    if (options.ondown?.(event) === false) return;
    pointerId = event.pointerId;
    startX = lastX = event.clientX;
    startY = lastY = event.clientY;
    moved = false;
    node.setPointerCapture(event.pointerId);
  }

  function onPointerMove(event: PointerEvent) {
    if (event.pointerId !== pointerId) return;
    move.totalX = event.clientX - startX;
    move.totalY = event.clientY - startY;
    if (!moved) {
      if (Math.hypot(move.totalX, move.totalY) < (options.threshold ?? DEFAULT_DRAG_THRESHOLD_PX)) return;
      moved = true;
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
    pointerId = NO_POINTER;
    if (node.hasPointerCapture(id)) node.releasePointerCapture(id);
    options.onend?.({ moved, cancelled, event });
  }

  const onPointerUp = (event: PointerEvent) => {
    if (event.pointerId === pointerId) finish(event, false);
  };
  const onPointerCancel = (event: PointerEvent) => {
    if (event.pointerId === pointerId) finish(event, true);
  };
  const onLostCapture = () => finish(null, true);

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
