// Geometry of the gate's horizontal level display: decibels to a percentage along the track.

/** Spacing of the labelled marks under the track, in dB. */
export const GATE_MARK_STEP_DB = 20;

export function dbToPercent(db: number, minDb: number, maxDb: number): number {
  if (maxDb <= minDb) return 0;
  return Math.min(1, Math.max(0, (db - minDb) / (maxDb - minDb))) * 100;
}

/** Labelled marks inside [minDb, maxDb], on multiples of `GATE_MARK_STEP_DB`. */
export function gateMarks(minDb: number, maxDb: number): number[] {
  const marks: number[] = [];
  for (let db = Math.ceil(minDb / GATE_MARK_STEP_DB) * GATE_MARK_STEP_DB; db <= maxDb; db += GATE_MARK_STEP_DB) {
    marks.push(db);
  }
  return marks;
}
