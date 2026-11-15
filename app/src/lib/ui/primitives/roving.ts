// Roving-focus helpers shared by radio groups, segmented controls, tabs and accordions.

export type Axis = "horizontal" | "vertical" | "both";

/** Index of the next enabled item from `from` in direction `step`, wrapping around; -1 if none. */
export function stepEnabled(items: readonly { disabled?: boolean }[], from: number, step: 1 | -1): number {
  const count = items.length;
  for (let offset = 1; offset <= count; offset++) {
    const index = (from + step * offset + count * offset) % count;
    if (!items[index].disabled) return index;
  }
  return -1;
}

/**
 * Resolves an arrow/Home/End key press to the index that should receive focus,
 * or null when the key is not a navigation key for the given axis.
 */
export function targetIndex(
  event: KeyboardEvent,
  items: readonly { disabled?: boolean }[],
  current: number,
  axis: Axis = "horizontal",
): number | null {
  const horizontal = axis !== "vertical";
  const vertical = axis !== "horizontal";
  switch (event.key) {
    case "ArrowRight":
      return horizontal ? stepEnabled(items, current, 1) : null;
    case "ArrowLeft":
      return horizontal ? stepEnabled(items, current, -1) : null;
    case "ArrowDown":
      return vertical ? stepEnabled(items, current, 1) : null;
    case "ArrowUp":
      return vertical ? stepEnabled(items, current, -1) : null;
    case "Home":
      return stepEnabled(items, -1, 1);
    case "End":
      return stepEnabled(items, items.length, -1);
    default:
      return null;
  }
}
