// Interaction shared by Knob and Fader: pointer drag, wheel, keyboard,
// double-click / Alt-click reset. Works in normalised 0..1 space; the owning
// component converts to real values.

import type { Action } from "svelte/action";
import { nonPassiveWheel, pointerDrag, wheelNotches } from "./actions";
import { clamp01 } from "./scales";

/** Slowdown while Shift is held and speed-up while Ctrl / Alt is held. */
export const FINE_FACTOR = 0.1;
export const COARSE_FACTOR = 4;
/** Normalised movement per wheel notch before modifiers. */
const WHEEL_NORM_PER_NOTCH = 0.02;
/** Key repeat multipliers. */
const PAGE_STEPS = 10;
const CTRL_KEY_STEPS = 10;
/** Quiet time after the last wheel tick that ends a wheel gesture. */
const WHEEL_GESTURE_IDLE_MS = 260;

export interface ValueControlOptions {
  /** Drag axis: "y" (up increases), "x" (right increases), or "both" (up and right increase). */
  axis: "x" | "y" | "both";
  /** Lock the pointer during drag so travel is not clamped by screen edges. */
  lockPointer?: boolean;
  disabled: boolean;
  wheel: boolean;
  /** Current position, 0..1. */
  norm: number;
  /** Normalised size of one arrow-key step. */
  stepNorm: number;
  /** Travel in pixels that maps to the full range at normal drag speed. */
  pixelsFullRange: () => number;
  /** Optional: position under the pointer for presses that should jump (fader track). Null = no jump. */
  jumpTo?: (event: PointerEvent) => number | null;
  /** Applies a position; returns true when the value actually changed. */
  set: (norm: number, fine: boolean) => boolean;
  reset: () => boolean;
  /** Called once when a gesture that changed the value ends. */
  commit: () => void;
  gestureStart: () => void;
  gestureEnd: () => void;
}

const KEY_DIRECTION: Record<string, number> = {
  ArrowUp: 1,
  ArrowRight: 1,
  ArrowDown: -1,
  ArrowLeft: -1,
  PageUp: PAGE_STEPS,
  PageDown: -PAGE_STEPS,
};

export const valueControl: Action<HTMLElement, ValueControlOptions> = (node, initial) => {
  let options = initial;
  let gestureActive = false;
  let changed = false;
  let dragNorm = 0;
  let pixelsPerFullRange = 1;
  let resetOnClick = false;
  let wheelTimer: ReturnType<typeof setTimeout> | undefined;

  function beginGesture() {
    if (gestureActive) return;
    gestureActive = true;
    changed = false;
    options.gestureStart();
  }

  function endGesture() {
    if (!gestureActive) return;
    gestureActive = false;
    if (changed) options.commit();
    options.gestureEnd();
  }

  function apply(norm: number, fine: boolean) {
    if (options.set(clamp01(norm), fine)) changed = true;
  }

  const dragOptions = {
    lockPointer: Boolean(initial.lockPointer),
    ondown(event: PointerEvent) {
      if (options.disabled) return false;
      event.preventDefault();
      node.focus({ preventScroll: true });
      resetOnClick = event.altKey;
      beginGesture();
      dragNorm = options.norm;
      pixelsPerFullRange = Math.max(options.pixelsFullRange(), 1);
      const jump = resetOnClick ? null : (options.jumpTo?.(event) ?? null);
      if (jump !== null) {
        dragNorm = clamp01(jump);
        apply(dragNorm, false);
      }
      return true;
    },
    onmove(move: { dx: number; dy: number; event: PointerEvent }) {
      const { event } = move;
      const fine = event.shiftKey;
      const factor = fine ? FINE_FACTOR : event.ctrlKey || event.altKey ? COARSE_FACTOR : 1;
      const travel =
        options.axis === "both" ? move.dx - move.dy : options.axis === "y" ? -move.dy : move.dx;
      dragNorm = clamp01(dragNorm + (travel / pixelsPerFullRange) * factor);
      apply(dragNorm, fine);
    },
    onend(end: { moved: boolean; cancelled: boolean }) {
      if (resetOnClick && !end.moved && !end.cancelled && options.reset()) changed = true;
      resetOnClick = false;
      endGesture();
    },
  };
  const drag = pointerDrag(node, dragOptions);

  function onDoubleClick() {
    if (options.disabled) return;
    beginGesture();
    if (options.reset()) changed = true;
    endGesture();
  }

  function onKeyDown(event: KeyboardEvent) {
    if (options.disabled || event.altKey || event.metaKey) return;
    let target: number | null = null;
    if (event.key === "Home") target = 0;
    else if (event.key === "End") target = 1;
    else if (event.key in KEY_DIRECTION) {
      const direction = KEY_DIRECTION[event.key];
      const isPage = Math.abs(direction) === PAGE_STEPS;
      const multiplier = isPage ? 1 : event.shiftKey ? FINE_FACTOR : event.ctrlKey ? CTRL_KEY_STEPS : 1;
      target = options.norm + direction * options.stepNorm * multiplier;
    }
    if (target === null) return;
    event.preventDefault();
    beginGesture();
    apply(target, event.shiftKey);
    endGesture();
  }

  function onWheel(event: WheelEvent) {
    if (options.disabled || !options.wheel) return;
    const notches = wheelNotches(event);
    if (notches === 0) return;
    event.preventDefault();
    beginGesture();
    const factor = event.shiftKey ? FINE_FACTOR : event.ctrlKey ? COARSE_FACTOR : 1;
    apply(options.norm + notches * WHEEL_NORM_PER_NOTCH * factor, event.shiftKey);
    clearTimeout(wheelTimer);
    wheelTimer = setTimeout(endGesture, WHEEL_GESTURE_IDLE_MS);
  }

  const wheel = nonPassiveWheel(node, onWheel);
  node.addEventListener("dblclick", onDoubleClick);
  node.addEventListener("keydown", onKeyDown);

  return {
    update(next) {
      options = next;
      drag?.update?.({ ...dragOptions, lockPointer: Boolean(next.lockPointer) });
    },
    destroy() {
      clearTimeout(wheelTimer);
      node.removeEventListener("dblclick", onDoubleClick);
      node.removeEventListener("keydown", onKeyDown);
      drag?.destroy?.();
      wheel?.destroy?.();
    },
  };
};
