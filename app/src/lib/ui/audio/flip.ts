// FLIP (first, last, invert, play) helpers for list reordering.

/** Rects of every element, including any transform currently applied to it. */
export function snapshotRects(elements: ReadonlyMap<string, HTMLElement>): Map<string, DOMRect> {
  const rects = new Map<string, DOMRect>();
  for (const [id, element] of elements) rects.set(id, element.getBoundingClientRect());
  return rects;
}

/** Smaller movements than this (in px) are not animated. */
const MIN_FLIP_DISTANCE_PX = 0.5;

/**
 * Call after the DOM has reached its final layout. Each element is put back at the position it had in
 * `before` with no transition, then released so the stylesheet's `transition: transform` animates it home.
 */
export function playFlip(elements: ReadonlyMap<string, HTMLElement>, before: ReadonlyMap<string, DOMRect>): void {
  const moved: HTMLElement[] = [];
  for (const [id, element] of elements) {
    const first = before.get(id);
    if (!first) continue;
    const last = element.getBoundingClientRect();
    const dx = first.left - last.left;
    const dy = first.top - last.top;
    if (Math.abs(dx) < MIN_FLIP_DISTANCE_PX && Math.abs(dy) < MIN_FLIP_DISTANCE_PX) continue;
    element.style.transition = "none";
    element.style.transform = `translate(${dx}px, ${dy}px)`;
    moved.push(element);
  }
  if (moved.length === 0) return;
  // Force a reflow so the inverted position is committed before the transition is re-enabled.
  void moved[0].offsetWidth;
  for (const element of moved) {
    element.style.transition = "";
    element.style.transform = "";
  }
}
