// Local equaliser response approximation (RBJ audio-EQ-cookbook biquads).
//
// EqGraph uses this only to feel instant while a node is dragged, and as a fallback when the caller
// supplies no `curve`. The backend's own response is the source of truth whenever it is provided.

import type { EqBand, EqBandKind } from "./types";

export const EQ_DEFAULT_SAMPLE_RATE = 48000;
/** Butterworth-like default quality factor. */
export const EQ_DEFAULT_Q = Math.SQRT1_2;

const GAIN_KINDS: ReadonlySet<EqBandKind> = new Set(["peak", "lowShelf", "highShelf"]);
const DB_PER_AMPLITUDE_DECADE = 20;
const SHELF_AND_PEAK_GAIN_DIVISOR = 40;

/** Peak and shelf bands have a gain; filters (high-pass, low-pass, notch, band-pass) only have frequency and Q. */
export function kindHasGain(kind: EqBandKind): boolean {
  return GAIN_KINDS.has(kind);
}

/** Squared magnitude of a biquad at normalised angular frequency `w`. */
function squaredMagnitude(b0: number, b1: number, b2: number, a0: number, a1: number, a2: number, w: number): number {
  const cos1 = Math.cos(w);
  const cos2 = Math.cos(2 * w);
  const numerator = b0 * b0 + b1 * b1 + b2 * b2 + 2 * (b0 * b1 + b1 * b2) * cos1 + 2 * b0 * b2 * cos2;
  const denominator = a0 * a0 + a1 * a1 + a2 * a2 + 2 * (a0 * a1 + a1 * a2) * cos1 + 2 * a0 * a2 * cos2;
  return numerator / denominator;
}

/** Magnitude in dB of one band at `frequencyHz`. */
export function bandMagnitudeDb(band: EqBand, frequencyHz: number, sampleRate = EQ_DEFAULT_SAMPLE_RATE): number {
  const centre = Math.min(Math.max(band.frequencyHz, 1), sampleRate / 2 - 1);
  const w0 = (2 * Math.PI * centre) / sampleRate;
  const cos = Math.cos(w0);
  const q = Math.max(band.q, 1e-3);
  const alpha = Math.sin(w0) / (2 * q);
  const amplitude = Math.pow(10, band.gainDb / SHELF_AND_PEAK_GAIN_DIVISOR);
  const w = (2 * Math.PI * frequencyHz) / sampleRate;

  let squared: number;
  switch (band.kind) {
    case "peak":
      squared = squaredMagnitude(
        1 + alpha * amplitude, -2 * cos, 1 - alpha * amplitude,
        1 + alpha / amplitude, -2 * cos, 1 - alpha / amplitude,
        w,
      );
      break;
    case "lowShelf": {
      const beta = 2 * Math.sqrt(amplitude) * alpha;
      squared = squaredMagnitude(
        amplitude * (amplitude + 1 - (amplitude - 1) * cos + beta),
        2 * amplitude * (amplitude - 1 - (amplitude + 1) * cos),
        amplitude * (amplitude + 1 - (amplitude - 1) * cos - beta),
        amplitude + 1 + (amplitude - 1) * cos + beta,
        -2 * (amplitude - 1 + (amplitude + 1) * cos),
        amplitude + 1 + (amplitude - 1) * cos - beta,
        w,
      );
      break;
    }
    case "highShelf": {
      const beta = 2 * Math.sqrt(amplitude) * alpha;
      squared = squaredMagnitude(
        amplitude * (amplitude + 1 + (amplitude - 1) * cos + beta),
        -2 * amplitude * (amplitude - 1 + (amplitude + 1) * cos),
        amplitude * (amplitude + 1 + (amplitude - 1) * cos - beta),
        amplitude + 1 - (amplitude - 1) * cos + beta,
        2 * (amplitude - 1 - (amplitude + 1) * cos),
        amplitude + 1 - (amplitude - 1) * cos - beta,
        w,
      );
      break;
    }
    case "highPass":
      squared = squaredMagnitude((1 + cos) / 2, -(1 + cos), (1 + cos) / 2, 1 + alpha, -2 * cos, 1 - alpha, w);
      break;
    case "lowPass":
      squared = squaredMagnitude((1 - cos) / 2, 1 - cos, (1 - cos) / 2, 1 + alpha, -2 * cos, 1 - alpha, w);
      break;
    case "notch":
      squared = squaredMagnitude(1, -2 * cos, 1, 1 + alpha, -2 * cos, 1 - alpha, w);
      break;
    case "bandPass":
      squared = squaredMagnitude(alpha, 0, -alpha, 1 + alpha, -2 * cos, 1 - alpha, w);
      break;
  }
  return (DB_PER_AMPLITUDE_DECADE / 2) * Math.log10(Math.max(squared, 1e-12));
}

/** Sums the response of every enabled band into `out` (allocated by the caller, one entry per frequency). */
export function eqResponseDb(
  bands: readonly EqBand[],
  frequenciesHz: ArrayLike<number>,
  out: Float64Array,
  sampleRate = EQ_DEFAULT_SAMPLE_RATE,
): Float64Array {
  for (let index = 0; index < frequenciesHz.length; index++) {
    let total = 0;
    for (let bandIndex = 0; bandIndex < bands.length; bandIndex++) {
      const band = bands[bandIndex];
      if (band.enabled) total += bandMagnitudeDb(band, frequenciesHz[index], sampleRate);
    }
    out[index] = total;
  }
  return out;
}

/** `count` log-spaced frequencies from `minHz` to `maxHz`. */
export function logFrequencies(minHz: number, maxHz: number, count: number): Float64Array {
  const result = new Float64Array(count);
  const ratio = maxHz / minHz;
  for (let index = 0; index < count; index++) result[index] = minHz * Math.pow(ratio, index / (count - 1));
  return result;
}
