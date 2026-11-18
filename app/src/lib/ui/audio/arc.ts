// SVG arc geometry. Angles are in degrees, 0 = 12 o'clock, positive = clockwise.

const DEG_TO_RAD = Math.PI / 180;
const HALF_TURN_DEG = 180;

export function polar(cx: number, cy: number, radius: number, angleDeg: number): { x: number; y: number } {
  const radians = angleDeg * DEG_TO_RAD;
  return { x: cx + radius * Math.sin(radians), y: cy - radius * Math.cos(radians) };
}

/** SVG path of a circular arc from `startDeg` clockwise to `endDeg`. */
export function arcPath(cx: number, cy: number, radius: number, startDeg: number, endDeg: number): string {
  const start = polar(cx, cy, radius, startDeg);
  const end = polar(cx, cy, radius, endDeg);
  const largeArc = Math.abs(endDeg - startDeg) > HALF_TURN_DEG ? 1 : 0;
  const sweep = endDeg >= startDeg ? 1 : 0;
  return `M${start.x.toFixed(3)} ${start.y.toFixed(3)}A${radius} ${radius} 0 ${largeArc} ${sweep} ${end.x.toFixed(3)} ${end.y.toFixed(3)}`;
}

/** Angle of a 0..1 position on a sweep centred on 12 o'clock. */
export function sweepAngle(norm: number, sweepDeg: number): number {
  return -sweepDeg / 2 + sweepDeg * norm;
}
