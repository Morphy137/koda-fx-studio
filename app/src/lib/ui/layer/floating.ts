// `floating` action: positions an element with `position: fixed` next to an anchor
// element or a screen point, and keeps it in place on scroll / resize.
// Writes `data-side`, `--arrow-x`, `--arrow-y` and `--available` on the element.
import type { Action } from "svelte/action";
import { computePosition, type Placement, type Point } from "./position";

export type Anchor = HTMLElement | Point;

export interface FloatingOptions {
  anchor: Anchor | null;
  placement?: Placement;
  /** Gap between anchor and layer, in px. */
  offset?: number;
  /** Cross-axis nudge, in px. */
  alignOffset?: number;
  /** Minimum distance kept from the viewport edges, in px. */
  padding?: number;
  /** Make the layer at least as wide as the anchor. */
  matchWidth?: boolean;
  flip?: boolean;
  /** Keeps the anchor centre this far from the layer's corners (see `PositionInput.arrowInset`). */
  arrowInset?: number;
}

const DEFAULT_OFFSET = 8;
const DEFAULT_PADDING = 8;

function anchorBox(anchor: Anchor) {
  if (anchor instanceof HTMLElement) {
    const rect = anchor.getBoundingClientRect();
    return { left: rect.left, top: rect.top, width: rect.width, height: rect.height };
  }
  return { left: anchor.x, top: anchor.y, width: 0, height: 0 };
}

export const floating: Action<HTMLElement, FloatingOptions> = (node, initial) => {
  let options = initial;
  let frame = 0;

  node.style.position = "fixed";
  node.style.top = "0";
  node.style.left = "0";

  const place = () => {
    frame = 0;
    if (!options?.anchor) return;
    const box = anchorBox(options.anchor);
    if (options.matchWidth) node.style.minWidth = `${box.width}px`;
    const position = computePosition({
      anchor: box,
      size: { width: node.offsetWidth, height: node.offsetHeight },
      viewport: {
        width: document.documentElement.clientWidth,
        height: document.documentElement.clientHeight,
      },
      placement: options.placement ?? "bottom-start",
      offset: options.offset ?? DEFAULT_OFFSET,
      alignOffset: options.alignOffset ?? 0,
      padding: options.padding ?? DEFAULT_PADDING,
      flip: options.flip ?? true,
      arrowInset: options.arrowInset ?? 0,
    });
    node.style.translate = `${Math.round(position.x)}px ${Math.round(position.y)}px`;
    node.dataset.side = position.side;
    node.style.setProperty("--arrow-x", `${position.arrowX}px`);
    node.style.setProperty("--arrow-y", `${position.arrowY}px`);
    node.style.setProperty("--available", `${position.available}px`);
  };

  const schedule = () => {
    if (!frame) frame = requestAnimationFrame(place);
  };

  place();
  const resizeObserver = new ResizeObserver(schedule);
  resizeObserver.observe(node);
  window.addEventListener("resize", schedule);
  window.addEventListener("scroll", schedule, { capture: true, passive: true });

  return {
    update(next) {
      options = next;
      place();
    },
    destroy() {
      cancelAnimationFrame(frame);
      resizeObserver.disconnect();
      window.removeEventListener("resize", schedule);
      window.removeEventListener("scroll", schedule, { capture: true });
    },
  };
};
