// Pure display helpers for audio values.

const DECIBELS_PER_DECADE = 20;
/** Bottom of the meter scale, in dBFS. */
export const METER_FLOOR_DB = -60;
/** Top of the meter scale, in dBFS. */
export const METER_CEILING_DB = 0;
const PERCENT = 100;

/** Converts a linear level to dBFS; silence maps to negative infinity. */
export function linearToDb(linear: number): number {
  if (!(linear > 0)) return Number.NEGATIVE_INFINITY;
  return DECIBELS_PER_DECADE * Math.log10(linear);
}

/** Clamps a dBFS value to the meter scale; silence maps to the floor. */
export function meterDb(linear: number): number {
  const db = linearToDb(linear);
  return Math.min(METER_CEILING_DB, Math.max(METER_FLOOR_DB, db));
}

/** Position of a linear level on the meter scale, 0 to 100. */
export function meterPercent(linear: number): number {
  const range = METER_CEILING_DB - METER_FLOOR_DB;
  return ((meterDb(linear) - METER_FLOOR_DB) / range) * PERCENT;
}

/** Text for a dBFS value with one decimal; the floor reads as "-∞". */
export function formatDb(db: number): string {
  if (db <= METER_FLOOR_DB) return "-∞";
  return db.toFixed(1);
}

/** Text for an optional millisecond value, or `null` when unknown. */
export function formatMilliseconds(value: number | null | undefined): string | null {
  if (value === null || value === undefined || !Number.isFinite(value)) return null;
  return value.toFixed(1);
}

/** Loudness the backend reports for silence, in LUFS. */
export const LOUDNESS_FLOOR_LUFS = -70;
const LUFS_DECIMALS = 1;

/** Text for a LUFS value, or `null` when it is at the silence floor or not a number. */
export function formatLufs(value: number | null | undefined): string | null {
  if (value === null || value === undefined || !Number.isFinite(value)) return null;
  if (value <= LOUDNESS_FLOOR_LUFS) return null;
  return value.toFixed(LUFS_DECIMALS);
}
