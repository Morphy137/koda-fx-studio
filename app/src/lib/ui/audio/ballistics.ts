// Meter ballistics: one-pole smoothing with separate attack / release, and peak hold.
// All helpers are allocation-free so they can run inside a requestAnimationFrame callback.

/** Level meter bar: fast attack, slower release (dB domain). */
export const LEVEL_ATTACK_MS = 18;
export const LEVEL_RELEASE_MS = 240;
/** Peak marker: instant attack, hold, then a slow fall. */
export const PEAK_HOLD_MS = 1400;
export const PEAK_FALL_DB_PER_S = 18;
/** Gain reduction: reduction appears almost instantly and recovers over ~200 ms. */
export const REDUCTION_ATTACK_MS = 8;
export const REDUCTION_RELEASE_MS = 190;
/** Spectrum bands (the backend already smooths them; this only fills the gaps between updates). */
export const SPECTRUM_ATTACK_MS = 45;
export const SPECTRUM_RELEASE_MS = 170;
/** LED columns. */
export const LED_ATTACK_MS = 20;
export const LED_RELEASE_MS = 160;
export const LED_HOLD_MS = 900;
export const LED_HOLD_FALL_PER_S = 1.2;
/** Loudness bars are slow by nature. */
export const LOUDNESS_SHORT_ATTACK_MS = 120;
export const LOUDNESS_SHORT_RELEASE_MS = 420;
export const LOUDNESS_MOMENTARY_ATTACK_MS = 40;
export const LOUDNESS_MOMENTARY_RELEASE_MS = 160;

/** A displayed value closer than this to its target counts as settled. */
export const SETTLE_EPSILON = 0.02;

/** Moves `current` toward `target` with an exponential response (attack when rising, release when falling). */
export function ballisticStep(
  current: number,
  target: number,
  dtMs: number,
  attackMs: number,
  releaseMs: number,
): number {
  const timeConstant = target > current ? attackMs : releaseMs;
  if (timeConstant <= 0) return target;
  const k = 1 - Math.exp(-dtMs / timeConstant);
  const next = current + (target - current) * k;
  return Math.abs(target - next) < SETTLE_EPSILON ? target : next;
}

/** Peak marker with a hold time and a linear fall. One instance per marker; `update` allocates nothing. */
export class PeakHold {
  value: number;
  private heldForMs = 0;
  private readonly holdMs: number;
  private readonly fallPerSecond: number;

  constructor(initial: number, holdMs: number, fallPerSecond: number) {
    this.value = initial;
    this.holdMs = holdMs;
    this.fallPerSecond = fallPerSecond;
  }

  reset(value: number): void {
    this.value = value;
    this.heldForMs = 0;
  }

  /** Advances the marker; `floor` is the lowest value it may fall to. Returns the marker position. */
  update(level: number, dtMs: number, floor: number): number {
    if (level >= this.value) {
      this.value = level;
      this.heldForMs = 0;
      return this.value;
    }
    this.heldForMs += dtMs;
    if (this.heldForMs > this.holdMs) {
      this.value = Math.max(level, floor, this.value - (this.fallPerSecond * dtMs) / 1000);
    }
    return this.value;
  }

  /** True while the marker still sits above `level` and therefore keeps animating. */
  isMoving(level: number): boolean {
    return this.value > level + SETTLE_EPSILON;
  }
}
