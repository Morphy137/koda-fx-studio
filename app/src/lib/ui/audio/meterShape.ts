// One shape for every bar meter: a dark rounded track with the fill inset uniformly inside it.
// The track (a DOM element) takes `--meter-radius` and `--meter-inset` as padding; the canvas sits
// inside that padding, so the fill and every marker drawn on it stay clear of the track outline.
// The fill's corners use the track radius minus the inset, which keeps both outlines concentric.

export const METER_TRACK_RADIUS_PX = 8;
export const METER_INSET_PX = 3;
export const METER_FILL_RADIUS_PX = METER_TRACK_RADIUS_PX - METER_INSET_PX;

/** Custom properties for the track element of a bar meter. */
const METER_TRACK_STYLE = `--meter-radius: ${METER_TRACK_RADIUS_PX}px; --meter-inset: ${METER_INSET_PX}px;`;

/** Adds the track properties in front of a caller's inline style. */
export function withMeterShape(style?: string | null): string {
  return `${METER_TRACK_STYLE}${style ?? ""}`;
}

/** Restricts later drawing to the whole inner area, with the fill radius. Call between save() and restore(). */
export function clipInner(ctx: CanvasRenderingContext2D, width: number, height: number): void {
  ctx.beginPath();
  ctx.roundRect(0, 0, width, height, METER_FILL_RADIUS_PX);
  ctx.clip();
}

/** Starts a path for a fill extent whose every corner uses the fill radius. */
export function fillExtentPath(ctx: CanvasRenderingContext2D, x: number, y: number, width: number, height: number): void {
  ctx.beginPath();
  ctx.roundRect(x, y, width, height, METER_FILL_RADIUS_PX);
}
