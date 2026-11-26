// Pure placement maths for floating layers: preferred side, flip when it does not
// fit, shift along the cross axis to stay inside the viewport, and arrow offsets.

export type Side = "top" | "bottom" | "left" | "right";
export type Align = "start" | "center" | "end";
export type Placement = Side | `${Side}-${Align}`;

export interface Point {
  x: number;
  y: number;
}

export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

export interface PositionInput {
  anchor: Box;
  size: { width: number; height: number };
  viewport: { width: number; height: number };
  placement: Placement;
  offset: number;
  /** Shifts the layer along the cross axis (e.g. to align a submenu with its row). */
  alignOffset: number;
  padding: number;
  flip: boolean;
  /** Minimum distance from the layer's corners to the anchor centre, so an arrow lands on a straight edge. */
  arrowInset?: number;
}

export interface PositionResult {
  x: number;
  y: number;
  side: Side;
  /** Space left on the chosen side, for max-height / max-width on lists. */
  available: number;
  /** Anchor centre expressed in the layer's own coordinates, for an arrow. */
  arrowX: number;
  arrowY: number;
}

const OPPOSITE: Record<Side, Side> = { top: "bottom", bottom: "top", left: "right", right: "left" };

export function parsePlacement(placement: Placement): { side: Side; align: Align } {
  const [side, align] = placement.split("-") as [Side, Align | undefined];
  return { side, align: align ?? "center" };
}

function spaceOn(side: Side, anchor: Box, viewport: PositionInput["viewport"], padding: number): number {
  switch (side) {
    case "top":
      return anchor.top - padding;
    case "bottom":
      return viewport.height - (anchor.top + anchor.height) - padding;
    case "left":
      return anchor.left - padding;
    case "right":
      return viewport.width - (anchor.left + anchor.width) - padding;
  }
}

function clamp(value: number, min: number, max: number): number {
  return Math.max(min, Math.min(value, Math.max(min, max)));
}

function alignedStart(align: Align, anchorStart: number, anchorSize: number, size: number): number {
  if (align === "start") return anchorStart;
  if (align === "end") return anchorStart + anchorSize - size;
  return anchorStart + anchorSize / 2 - size / 2;
}

export function computePosition(input: PositionInput): PositionResult {
  const { anchor, size, viewport, offset, alignOffset, padding } = input;
  const inset = Math.min(input.arrowInset ?? 0, Math.min(size.width, size.height) / 2);
  const { side: preferred, align } = parsePlacement(input.placement);
  const needed = (preferred === "top" || preferred === "bottom" ? size.height : size.width) + offset;
  const preferredSpace = spaceOn(preferred, anchor, viewport, padding);

  let side = preferred;
  if (input.flip && needed > preferredSpace && spaceOn(OPPOSITE[preferred], anchor, viewport, padding) > preferredSpace) {
    side = OPPOSITE[preferred];
  }

  const isVertical = side === "top" || side === "bottom";
  let x: number;
  let y: number;
  if (isVertical) {
    y = side === "top" ? anchor.top - offset - size.height : anchor.top + anchor.height + offset;
    const centre = anchor.left + anchor.width / 2;
    x = clamp(
      clamp(alignedStart(align, anchor.left, anchor.width, size.width) + alignOffset, centre + inset - size.width, centre - inset),
      padding,
      viewport.width - padding - size.width,
    );
  } else {
    x = side === "left" ? anchor.left - offset - size.width : anchor.left + anchor.width + offset;
    const centre = anchor.top + anchor.height / 2;
    y = clamp(
      clamp(alignedStart(align, anchor.top, anchor.height, size.height) + alignOffset, centre + inset - size.height, centre - inset),
      padding,
      viewport.height - padding - size.height,
    );
  }

  const available = isVertical
    ? spaceOn(side, anchor, viewport, padding) - offset
    : viewport.height - padding * 2;

  return {
    x,
    y,
    side,
    available: Math.max(0, available),
    arrowX: anchor.left + anchor.width / 2 - x,
    arrowY: anchor.top + anchor.height / 2 - y,
  };
}
