// Pure display helpers for audio values.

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
