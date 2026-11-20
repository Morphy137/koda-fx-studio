// One layer manager for everything that floats above the app: a shared portal
// target, a stacking order by layer kind, and Escape / outside-click dismissal that
// always closes the topmost layer first (so a submenu closes before its parent).
import type { Action } from "svelte/action";

export type LayerKind = "modal" | "popover" | "toast" | "tooltip";
export type DismissReason = "escape" | "outside";

export interface LayerOptions {
  kind: LayerKind;
  onDismiss?: (reason: DismissReason) => void;
  /** Clicking this element counts as "inside" (the trigger toggles the layer itself). */
  anchor?: HTMLElement | null;
  dismissOnOutside?: boolean;
  dismissOnEscape?: boolean;
}

interface Entry {
  node: HTMLElement;
  options: LayerOptions;
}

const ROOT_ID = "fs-layer-root";
/** Popovers sit above modals so a Select inside a dialog opens over it. */
const Z_BASE: Record<LayerKind, number> = { modal: 1000, popover: 2000, toast: 3000, tooltip: 4000 };

const stack: Entry[] = [];
let listening = false;
let outsideDismissPending = false;
let resetDismissTimer: ReturnType<typeof setTimeout> | undefined;

/** True right after an outside pointerdown dismissed a floating layer (prevents backdrop click-through). */
export function dismissedOnPointerDown(): boolean {
  return outsideDismissPending;
}

/** The single element every floating layer is rendered into. */
export function layerRoot(): HTMLElement {
  const existing = document.getElementById(ROOT_ID);
  if (existing) return existing;
  const root = document.createElement("div");
  root.id = ROOT_ID;
  document.body.appendChild(root);
  return root;
}

/** Moves the element into the layer root so no scroll container or transform can clip it. */
export const portal: Action<HTMLElement> = (node) => {
  layerRoot().appendChild(node);
  return {
    destroy() {
      node.remove();
    },
  };
};

function isInside(entry: Entry, target: Node): boolean {
  return entry.node.contains(target) || (entry.options.anchor?.contains(target) ?? false);
}

function onPointerDown(event: PointerEvent) {
  const target = event.target;
  if (!(target instanceof Node)) return;
  let dismissedAny = false;
  for (const entry of [...stack].reverse()) {
    if (isInside(entry, target)) break;
    if (entry.options.dismissOnOutside !== false) {
      entry.options.onDismiss?.("outside");
      dismissedAny = true;
    }
  }
  if (dismissedAny) {
    outsideDismissPending = true;
    clearTimeout(resetDismissTimer);
    resetDismissTimer = setTimeout(() => {
      outsideDismissPending = false;
    }, 0);
  }
}

function onKeyDown(event: KeyboardEvent) {
  if (event.key !== "Escape" || event.defaultPrevented) return;
  const top = [...stack].reverse().find((entry) => entry.options.dismissOnEscape !== false);
  if (!top) return;
  event.preventDefault();
  event.stopPropagation();
  top.options.onDismiss?.("escape");
}

function listen() {
  if (listening) return;
  listening = true;
  document.addEventListener("pointerdown", onPointerDown, true);
  document.addEventListener("keydown", onKeyDown, true);
}

function unlisten() {
  if (!listening || stack.length > 0) return;
  listening = false;
  document.removeEventListener("pointerdown", onPointerDown, true);
  document.removeEventListener("keydown", onKeyDown, true);
}

/** Registers a layer in the stack: z-index by kind, Escape and outside-click dismissal. */
export const layer: Action<HTMLElement, LayerOptions> = (node, initial) => {
  const entry: Entry = { node, options: initial };
  stack.push(entry);
  node.style.zIndex = String(Z_BASE[initial.kind] + stack.length);
  listen();
  return {
    update(next) {
      entry.options = next;
    },
    destroy() {
      stack.splice(stack.indexOf(entry), 1);
      unlisten();
    },
  };
};
