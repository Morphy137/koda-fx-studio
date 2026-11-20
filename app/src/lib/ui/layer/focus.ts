// Focus helpers for dialogs and menus.
import type { Action } from "svelte/action";

const FOCUSABLE_SELECTOR = [
  "a[href]",
  "button:not([disabled])",
  'input:not([disabled]):not([type="hidden"])',
  "select:not([disabled])",
  "textarea:not([disabled])",
  '[tabindex]:not([tabindex="-1"])',
].join(",");

export function focusableIn(root: HTMLElement): HTMLElement[] {
  return Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter(
    (element) => element.getClientRects().length > 0 && !element.closest("[inert]"),
  );
}

export interface FocusTrapOptions {
  /** Element (or resolver) to focus first; defaults to the first focusable, then the root. */
  initialFocus?: HTMLElement | (() => HTMLElement | null | undefined) | null;
  /** Whether destroying the trap restores focus to the previously focused element (defaults to true). */
  restoreFocus?: boolean | (() => boolean);
}

/** Traps Tab inside the node, focuses into it on mount and optionally restores focus on destroy. */
export const focusTrap: Action<HTMLElement, FocusTrapOptions | undefined> = (node, options) => {
  let currentOptions = options;
  const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  // Deferred one frame: a parent action (e.g. `portal`) may still be moving the node into the document.
  const frame = requestAnimationFrame(() => {
    const target =
      typeof currentOptions?.initialFocus === "function"
        ? currentOptions.initialFocus()
        : currentOptions?.initialFocus;
    (target ?? focusableIn(node)[0] ?? node).focus({ preventScroll: true });
  });

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key !== "Tab") return;
    const items = focusableIn(node);
    if (items.length === 0) {
      event.preventDefault();
      node.focus();
      return;
    }
    const first = items[0];
    const last = items[items.length - 1];
    const active = document.activeElement;
    if (event.shiftKey && (active === first || active === node)) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && active === last) {
      event.preventDefault();
      first.focus();
    }
  };
  node.addEventListener("keydown", onKeyDown);

  return {
    update(next) {
      currentOptions = next;
    },
    destroy() {
      cancelAnimationFrame(frame);
      node.removeEventListener("keydown", onKeyDown);
      const shouldRestore =
        typeof currentOptions?.restoreFocus === "function"
          ? currentOptions.restoreFocus()
          : (currentOptions?.restoreFocus ?? true);
      if (shouldRestore && previous?.isConnected) previous.focus({ preventScroll: true });
    },
  };
};
