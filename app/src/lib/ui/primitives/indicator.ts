// `trackActive` action: keeps `--ind-x` / `--ind-w` on a container in sync with the
// position and width of its active child, so a single indicator element can slide
// between options. The container must be `position: relative`.
// `data-indicator="ready"` is set after the first measurement so the initial
// placement does not animate.
import type { Action } from "svelte/action";

const WATCHED_ATTRIBUTES = ["aria-selected", "aria-checked", "aria-pressed"];

export const trackActive: Action<HTMLElement, string> = (node, selector) => {
  let activeSelector = selector;
  let frame = 0;

  const measure = () => {
    const active = node.querySelector<HTMLElement>(activeSelector);
    node.style.setProperty("--ind-x", `${active?.offsetLeft ?? 0}px`);
    node.style.setProperty("--ind-w", `${active?.offsetWidth ?? 0}px`);
    node.dataset.indicatorVisible = active ? "true" : "false";
  };

  measure();
  // Two frames: the first paints the unanimated position, the second enables transitions.
  frame = requestAnimationFrame(() => {
    frame = requestAnimationFrame(() => {
      node.dataset.indicator = "ready";
    });
  });

  const mutations = new MutationObserver(measure);
  mutations.observe(node, { subtree: true, childList: true, attributes: true, attributeFilter: WATCHED_ATTRIBUTES });
  const resizes = new ResizeObserver(measure);
  resizes.observe(node);
  for (const child of Array.from(node.children)) resizes.observe(child);
  void document.fonts?.ready.then(measure);

  return {
    update(next) {
      activeSelector = next;
      measure();
    },
    destroy() {
      cancelAnimationFrame(frame);
      mutations.disconnect();
      resizes.disconnect();
    },
  };
};
