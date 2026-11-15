// Pure value mapping helpers: linear / log / bipolar scales and dB conversions.

export type Scale = "linear" | "log";

export interface ScaleSpec {
  min: number;
  max: number;
  scale?: Scale;
}

/** Digits shown by default when a control has no explicit step. */
const DEFAULT_DECIMALS_SMALL_RANGE = 2;
const DEFAULT_DECIMALS_MEDIUM_RANGE = 1;
const SMALL_RANGE_LIMIT = 10;
const MEDIUM_RANGE_LIMIT = 100;
const MAX_STEP_DECIMALS = 6;

export const SILENCE_DB = -120;

export function clamp(value: number, min: number, max: number): number {
  return value < min ? min : value > max ? max : value;
}

export function clamp01(value: number): number {
  return value < 0 ? 0 : value > 1 ? 1 : value;
}

/** A log scale needs a strictly positive range; anything else falls back to linear. */
export function resolveScale(spec: ScaleSpec): Scale {
  return spec.scale === "log" && spec.min > 0 && spec.max > spec.min ? "log" : "linear";
}

/** Value to 0..1 position along the control's travel. */
export function valueToNorm(value: number, spec: ScaleSpec): number {
  const { min, max } = spec;
  if (max === min) return 0;
  const clamped = clamp(value, Math.min(min, max), Math.max(min, max));
  if (resolveScale(spec) === "log") {
    return clamp01(Math.log(clamped / min) / Math.log(max / min));
  }
  return clamp01((clamped - min) / (max - min));
}

/** 0..1 travel position back to a value. */
export function normToValue(norm: number, spec: ScaleSpec): number {
  const { min, max } = spec;
  const t = clamp01(norm);
  if (resolveScale(spec) === "log") {
    return min * Math.pow(max / min, t);
  }
  return min + (max - min) * t;
}

/** Number of decimals needed to display multiples of `step` exactly. */
export function decimalsOf(step: number): number {
  if (!Number.isFinite(step) || step <= 0) return 0;
  for (let decimals = 0; decimals < MAX_STEP_DECIMALS; decimals++) {
    const scaled = step * Math.pow(10, decimals);
    if (Math.abs(scaled - Math.round(scaled)) < 1e-9) return decimals;
  }
  return MAX_STEP_DECIMALS;
}

/** Rounds `value` to the nearest multiple of `step` counted from `origin`, free of float noise. */
export function snapToStep(value: number, step: number, origin: number): number {
  if (!(step > 0)) return value;
  const snapped = origin + Math.round((value - origin) / step) * step;
  const decimals = Math.max(decimalsOf(step), decimalsOf(origin));
  return Number(snapped.toFixed(decimals));
}

/** Digits-only default readout. */
export function defaultFormat(value: number, spec: ScaleSpec, step = 0): string {
  const span = Math.abs(spec.max - spec.min);
  let decimals = decimalsOf(step);
  if (step <= 0) {
    decimals =
      span < SMALL_RANGE_LIMIT
        ? DEFAULT_DECIMALS_SMALL_RANGE
        : span < MEDIUM_RANGE_LIMIT
          ? DEFAULT_DECIMALS_MEDIUM_RANGE
          : 0;
  }
  return value.toFixed(decimals);
}

/** Lenient number parser for typed entry: accepts a decimal comma and trailing characters. */
export function parseNumber(text: string): number | null {
  const parsed = Number.parseFloat(text.trim().replace(",", "."));
  return Number.isFinite(parsed) ? parsed : null;
}

/** Normalised span [from, to] an arc covers for a value, growing from `originNorm`. */
export function arcSpan(norm: number, originNorm: number): { from: number; to: number } {
  return norm >= originNorm ? { from: originNorm, to: norm } : { from: norm, to: originNorm };
}

export function dbToLinear(db: number): number {
  return Math.pow(10, db / 20);
}

export function linearToDb(linear: number, floorDb = SILENCE_DB): number {
  if (!(linear > 0)) return floorDb;
  return Math.max(floorDb, 20 * Math.log10(linear));
}

/** dB position inside [minDb, maxDb] as 0..1. */
export function dbToNorm(db: number, minDb: number, maxDb: number): number {
  if (maxDb === minDb || Number.isNaN(db)) return 0;
  return clamp01((db - minDb) / (maxDb - minDb));
}

/** Replaces NaN / -Infinity readings with a finite floor. */
export function finiteDb(db: number, floorDb: number): number {
  return Number.isNaN(db) || db < floorDb ? floorDb : db;
}
