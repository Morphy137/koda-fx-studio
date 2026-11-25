// Motion helpers. Durations and easings are read from the design tokens
// (--dur-*, --ease-*), so they collapse to nothing under reduced motion
// (tokens.css sets every --dur-* to 0ms) and follow any future token change.
import type { Action } from "svelte/action";
import type { TransitionConfig } from "svelte/transition";

export type DurationToken = "--dur-1" | "--dur-2" | "--dur-3" | "--dur-4";
export type EasingToken = "--ease-out" | "--ease-in-out" | "--ease-spring";

const BEZIER_ITERATIONS = 8;
const BEZIER_EPSILON = 1e-4;
const PRESS_MIN_VISIBLE_MS = 70;
const STAGGER_STEP_MS = 40;
const ENTER_DISTANCE_PX = 8;
const POP_START_SCALE = 0.92;

function rootStyle(): CSSStyleDeclaration | null {
  return typeof document === "undefined" ? null : getComputedStyle(document.documentElement);
}

/** Reads a duration token in milliseconds (0 under reduced motion). */
export function tokenMs(token: DurationToken): number {
  const raw = rootStyle()?.getPropertyValue(token).trim() ?? "";
  const value = parseFloat(raw);
  if (Number.isNaN(value)) return 0;
  return raw.endsWith("ms") ? value : value * 1000;
}

/** True when the tokens currently collapse motion (OS preference or in-app setting). */
export function motionReduced(): boolean {
  return tokenMs("--dur-3") === 0;
}

function cubicBezier(x1: number, y1: number, x2: number, y2: number): (t: number) => number {
  const sample = (a: number, b: number, s: number) => ((1 - 3 * b + 3 * a) * s + (3 * b - 6 * a)) * s * s + 3 * a * s;
  const slope = (s: number) => 3 * (1 - 3 * x2 + 3 * x1) * s * s + 2 * (3 * x2 - 6 * x1) * s + 3 * x1;
  return (x) => {
    if (x <= 0) return 0;
    if (x >= 1) return 1;
    let s = x;
    for (let i = 0; i < BEZIER_ITERATIONS; i++) {
      const error = sample(x1, x2, s) - x;
      if (Math.abs(error) < BEZIER_EPSILON) break;
      const derivative = slope(s);
      if (Math.abs(derivative) < BEZIER_EPSILON) break;
      s -= error / derivative;
    }
    return sample(y1, y2, s);
  };
}

/** Parses an --ease-* token (cubic-bezier) into a JS easing function; linear on failure. */
export function tokenEasing(token: EasingToken): (t: number) => number {
  const raw = rootStyle()?.getPropertyValue(token) ?? "";
  const match = /cubic-bezier\(([^)]+)\)/.exec(raw);
  const numbers = match?.[1].split(",").map(parseFloat);
  if (!numbers || numbers.length !== 4 || numbers.some(Number.isNaN)) return (t) => t;
  return cubicBezier(numbers[0], numbers[1], numbers[2], numbers[3]);
}

function ownTransform(node: Element): string {
  const transform = getComputedStyle(node).transform;
  return transform === "none" ? "" : transform;
}

/* ------------------------------ Svelte transitions ------------------------------ */

export interface TransitionParams {
  duration?: number;
  delay?: number;
  easing?: (t: number) => number;
}

export interface FlyParams extends TransitionParams {
  x?: number;
  y?: number;
}

export interface PopParams extends TransitionParams {
  scale?: number;
  /** CSS transform-origin, e.g. "top left"; useful for floating layers. */
  origin?: string;
  /** Overshoots slightly on the way in. */
  spring?: boolean;
}

export type SlideSide = "left" | "right" | "top" | "bottom";

export interface SlideParams extends TransitionParams {
  side?: SlideSide;
}

export function fade(_node: Element, params: TransitionParams = {}): TransitionConfig {
  return {
    duration: params.duration ?? tokenMs("--dur-2"),
    delay: params.delay ?? 0,
    easing: params.easing ?? tokenEasing("--ease-out"),
    css: (t) => `opacity: ${t}`,
  };
}

export function flyIn(node: Element, params: FlyParams = {}): TransitionConfig {
  const { x = 0, y = ENTER_DISTANCE_PX } = params;
  const base = ownTransform(node);
  return {
    duration: params.duration ?? tokenMs("--dur-3"),
    delay: params.delay ?? 0,
    easing: params.easing ?? tokenEasing("--ease-out"),
    css: (t, u) => `opacity: ${t}; transform: ${base} translate(${x * u}px, ${y * u}px)`,
  };
}

export function popIn(node: Element, params: PopParams = {}): TransitionConfig {
  const { scale = POP_START_SCALE, origin, spring = false } = params;
  const base = ownTransform(node);
  return {
    duration: params.duration ?? tokenMs("--dur-3"),
    delay: params.delay ?? 0,
    easing: params.easing ?? tokenEasing(spring ? "--ease-spring" : "--ease-out"),
    css: (t) => {
      const originRule = origin ? `transform-origin: ${origin};` : "";
      return `${originRule} opacity: ${Math.min(1, t * 1.6)}; transform: ${base} scale(${scale + (1 - scale) * t})`;
    },
  };
}

/** Slides a panel in from (and back out to) a window edge. */
export function slideIn(node: Element, params: SlideParams = {}): TransitionConfig {
  const { side = "right" } = params;
  const base = ownTransform(node);
  const rect = node.getBoundingClientRect();
  const distance = side === "left" || side === "right" ? rect.width : rect.height;
  const sign = side === "left" || side === "top" ? -1 : 1;
  const axis = side === "left" || side === "right" ? "X" : "Y";
  return {
    duration: params.duration ?? tokenMs("--dur-4"),
    delay: params.delay ?? 0,
    easing: params.easing ?? tokenEasing("--ease-out"),
    css: (_t, u) => `transform: ${base} translate${axis}(${sign * distance * u}px)`,
  };
}

/**
 * Expands a block from zero vertical dimensions (with a subtle vertical offset) on enter and
 * collapses back to zero on exit so surrounding layout shifts smoothly.
 */
export function expandSlide(node: Element, params: FlyParams = {}): TransitionConfig {
  const { x = 0, y = 0 } = params;
  const style = getComputedStyle(node);
  const height = parseFloat(style.height);
  const paddingTop = parseFloat(style.paddingTop);
  const paddingBottom = parseFloat(style.paddingBottom);
  const marginTop = parseFloat(style.marginTop);
  const marginBottom = parseFloat(style.marginBottom);
  const parsedOpacity = parseFloat(style.opacity);
  const opacity = Number.isNaN(parsedOpacity) ? 1 : parsedOpacity;
  const base = ownTransform(node);
  const duration = params.duration ?? tokenMs("--dur-3");
  const easing = params.easing ?? tokenEasing("--ease-out");

  if (duration <= 0) {
    return {
      duration: 0,
      delay: 0,
      easing,
      css: () => `opacity: ${opacity}`,
    };
  }

  const basePrefix = base ? `${base} ` : "";

  return {
    duration,
    delay: params.delay ?? 0,
    easing,
    css: (t, u) => {
      const translate = x ? `translate(${x * u}px, ${y * u}px)` : `translateY(${y * u}px)`;
      const parts = [
        "overflow: hidden",
        "min-height: 0",
        `opacity: ${t * opacity}`,
      ];
      if (!Number.isNaN(height)) parts.push(`height: ${t * height}px`);
      if (!Number.isNaN(paddingTop)) parts.push(`padding-top: ${t * paddingTop}px`);
      if (!Number.isNaN(paddingBottom)) parts.push(`padding-bottom: ${t * paddingBottom}px`);
      if (!Number.isNaN(marginTop)) parts.push(`margin-top: ${t * marginTop}px`);
      if (!Number.isNaN(marginBottom)) parts.push(`margin-bottom: ${t * marginBottom}px`);
      parts.push(`transform: ${basePrefix}${translate}`);
      return parts.join("; ");
    },
  };
}

/* ------------------------------------ Actions ------------------------------------ */

/**
 * Press feedback for `.slab` elements: marks the node `data-pressed="true"` while the
 * pointer or Space/Enter holds it, so the CSS pushes it onto its shadow and releases
 * with a spring. Keeps the pressed look visible for a minimum moment on quick taps.
 */
export const press: Action<HTMLElement> = (node) => {
  let pressedAt = 0;
  let releaseTimer: ReturnType<typeof setTimeout> | undefined;

  const isDisabled = () => node.matches(":disabled, [aria-disabled='true']");

  const release = () => {
    window.removeEventListener("pointerup", release);
    window.removeEventListener("pointercancel", release);
    const remaining = PRESS_MIN_VISIBLE_MS - (performance.now() - pressedAt);
    clearTimeout(releaseTimer);
    releaseTimer = setTimeout(() => node.removeAttribute("data-pressed"), Math.max(0, remaining));
  };

  const engage = () => {
    if (isDisabled()) return;
    clearTimeout(releaseTimer);
    pressedAt = performance.now();
    node.setAttribute("data-pressed", "true");
  };

  const onPointerDown = (event: PointerEvent) => {
    if (event.button !== 0) return;
    engage();
    window.addEventListener("pointerup", release);
    window.addEventListener("pointercancel", release);
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.repeat || (event.key !== " " && event.key !== "Enter")) return;
    engage();
  };
  const onKeyUp = (event: KeyboardEvent) => {
    if (event.key === " " || event.key === "Enter") release();
  };

  node.addEventListener("pointerdown", onPointerDown);
  node.addEventListener("keydown", onKeyDown);
  node.addEventListener("keyup", onKeyUp);
  node.addEventListener("blur", release);

  return {
    destroy() {
      clearTimeout(releaseTimer);
      window.removeEventListener("pointerup", release);
      window.removeEventListener("pointercancel", release);
      node.removeEventListener("pointerdown", onPointerDown);
      node.removeEventListener("keydown", onKeyDown);
      node.removeEventListener("keyup", onKeyUp);
      node.removeEventListener("blur", release);
      node.removeAttribute("data-pressed");
    },
  };
};

/** Marks the node `data-hover="true"` for mouse/pen hover (use with the `.liftable` class). */
export const hoverLift: Action<HTMLElement> = (node) => {
  const enter = (event: PointerEvent) => {
    if (event.pointerType !== "touch") node.setAttribute("data-hover", "true");
  };
  const leave = () => node.removeAttribute("data-hover");
  node.addEventListener("pointerenter", enter);
  node.addEventListener("pointerleave", leave);
  return {
    destroy() {
      node.removeEventListener("pointerenter", enter);
      node.removeEventListener("pointerleave", leave);
    },
  };
};

export interface StaggerParams {
  index: number;
  step?: number;
  distance?: number;
}

/** Entrance for list items: rises and fades in, each item delayed by its index. */
export const staggerIn: Action<HTMLElement, StaggerParams> = (node, params) => {
  const duration = tokenMs("--dur-3");
  if (!params || duration === 0 || typeof node.animate !== "function") return;
  const { index, step = STAGGER_STEP_MS, distance = ENTER_DISTANCE_PX } = params;
  node.animate(
    [
      { opacity: 0, transform: `translateY(${distance}px)` },
      { opacity: 1, transform: "translateY(0)" },
    ],
    { duration, delay: index * step, easing: getComputedStyle(document.documentElement).getPropertyValue("--ease-out"), fill: "backwards" },
  );
};
