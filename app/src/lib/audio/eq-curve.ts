// Geometry of the equaliser response curve: log-frequency axis, fixed decibel range.

export const EQ_MIN_HZ = 20;
export const EQ_MAX_HZ = 20_000;
/** The curve spans plus and minus this many decibels. */
export const EQ_RANGE_DB = 24;
/** Frequencies evaluated for the curve. */
export const EQ_CURVE_POINTS = 160;
export const EQ_VIEW_WIDTH = 480;
export const EQ_VIEW_HEIGHT = 160;
/** Vertical grid lines, in hertz. */
export const EQ_GRID_HZ = [50, 100, 200, 500, 1000, 2000, 5000, 10000];
/** Horizontal grid lines, in decibels. */
export const EQ_GRID_DB = [-18, -12, -6, 0, 6, 12, 18];

const GRID_LABEL_DECIMALS = 0;

/** Log-spaced frequencies from `EQ_MIN_HZ` to `EQ_MAX_HZ`. */
export function curveFrequencies(count: number = EQ_CURVE_POINTS): number[] {
  const ratio = EQ_MAX_HZ / EQ_MIN_HZ;
  return Array.from({ length: count }, (_, index) => EQ_MIN_HZ * Math.pow(ratio, index / (count - 1)));
}

export function frequencyToX(hertz: number): number {
  const fraction = Math.log(hertz / EQ_MIN_HZ) / Math.log(EQ_MAX_HZ / EQ_MIN_HZ);
  return fraction * EQ_VIEW_WIDTH;
}

export function decibelsToY(decibels: number): number {
  const clamped = Math.min(EQ_RANGE_DB, Math.max(-EQ_RANGE_DB, decibels));
  return ((EQ_RANGE_DB - clamped) / (2 * EQ_RANGE_DB)) * EQ_VIEW_HEIGHT;
}

/** SVG path of the response; empty when the data does not match the frequencies. */
export function buildCurvePath(frequencies: number[], response: number[]): string {
  if (response.length !== frequencies.length || response.length === 0) return "";
  return response
    .map((decibels, index) => {
      const command = index === 0 ? "M" : "L";
      return `${command}${frequencyToX(frequencies[index]).toFixed(1)} ${decibelsToY(decibels).toFixed(1)}`;
    })
    .join(" ");
}

/** Short text for a grid frequency: 50, 1k, 10k. */
export function formatGridFrequency(hertz: number): string {
  if (hertz < 1000) return hertz.toFixed(GRID_LABEL_DECIMALS);
  return `${(hertz / 1000).toFixed(GRID_LABEL_DECIMALS)}k`;
}
