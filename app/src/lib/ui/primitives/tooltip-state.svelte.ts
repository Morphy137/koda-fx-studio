// `tooltip` action and the shared state behind the single tooltip layer.
// Works on hover (mouse/pen) and keyboard focus, hides on Escape, press and scroll.
// The tooltip layer is mounted into the layer root on first use.
import { mount, untrack } from "svelte";
import type { Action } from "svelte/action";
import { layerRoot } from "../layer/layers";
import type { Placement } from "../layer/position";
import TooltipLayer from "./TooltipLayer.svelte";

export interface TooltipOptions {
  text: string;
  /** Keyboard shortcut hint shown after the text as a key cap, e.g. "Ctrl+M". */
  shortcut?: string;
  placement?: Placement;
  /** Hover delay in ms before the first tooltip shows. */
  delay?: number;
  disabled?: boolean;
}

export interface ActiveTooltip {
  id: string;
  text: string;
  shortcut?: string;
  anchor: HTMLElement;
  placement: Placement;
}

export const TOOLTIP_ID = "fs-tooltip";
const HOVER_DELAY_MS = 450;
/** A tooltip shown again this soon after one hid appears with no delay. */
const WARM_WINDOW_MS = 250;

export const activeTooltip = $state<{ current: ActiveTooltip | null }>({ current: null });

let layerMounted = false;
let hiddenAt = 0;

function ensureLayer() {
  if (layerMounted) return;
  layerMounted = true;
  mount(TooltipLayer, { target: layerRoot() });
}

/** Hides any active tooltip (optionally scoped to `anchor`). Safe before DOM moves. */
export function hideTooltip(anchor?: HTMLElement): void {
  if (anchor?.getAttribute("aria-describedby") === TOOLTIP_ID) {
    anchor.removeAttribute("aria-describedby");
  }
  if (!activeTooltip.current || (anchor && activeTooltip.current.anchor !== anchor)) return;
  activeTooltip.current = null;
  hiddenAt = performance.now();
}

export const tooltip: Action<HTMLElement, TooltipOptions | string> = (node, initial) => {
  let options: TooltipOptions = typeof initial === "string" ? { text: initial } : (initial ?? { text: "" });
  let timer: ReturnType<typeof setTimeout> | undefined;

  const show = () => {
    if (options.disabled || !options.text) return;
    ensureLayer();
    activeTooltip.current = {
      id: TOOLTIP_ID,
      text: options.text,
      shortcut: options.shortcut,
      anchor: node,
      placement: options.placement ?? "top",
    };
    node.setAttribute("aria-describedby", TOOLTIP_ID);
  };

  const schedule = (delay: number) => {
    clearTimeout(timer);
    timer = setTimeout(show, delay);
  };

  const cancel = () => {
    clearTimeout(timer);
    hideTooltip(node);
    node.removeAttribute("aria-describedby");
  };

  const onPointerEnter = (event: PointerEvent) => {
    if (event.pointerType === "touch") return;
    const warm = performance.now() - hiddenAt < WARM_WINDOW_MS;
    schedule(warm ? 0 : (options.delay ?? HOVER_DELAY_MS));
  };
  const onFocus = () => {
    if (node.matches(":focus-visible")) schedule(0);
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "Escape") cancel();
  };

  node.addEventListener("pointerenter", onPointerEnter);
  node.addEventListener("pointerleave", cancel);
  node.addEventListener("pointerdown", cancel);
  node.addEventListener("focus", onFocus);
  node.addEventListener("blur", cancel);
  node.addEventListener("keydown", onKeyDown);

  return {
    update(next) {
      options = typeof next === "string" ? { text: next } : (next ?? { text: "" });
      // Svelte runs `update` inside an effect: reading `activeTooltip.current` there would make the
      // effect depend on the state it writes and loop. Read untracked, write only on a real change.
      untrack(() => {
        const active = activeTooltip.current;
        if (active?.anchor !== node) return;
        if (options.disabled || !options.text) {
          hideTooltip(node);
          return;
        }
        const placement = options.placement ?? active.placement;
        const unchanged =
          active.text === options.text && active.shortcut === options.shortcut && active.placement === placement;
        if (!unchanged) {
          activeTooltip.current = { ...active, text: options.text, shortcut: options.shortcut, placement };
        }
      });
    },
    destroy() {
      cancel();
      node.removeEventListener("pointerenter", onPointerEnter);
      node.removeEventListener("pointerleave", cancel);
      node.removeEventListener("pointerdown", cancel);
      node.removeEventListener("focus", onFocus);
      node.removeEventListener("blur", cancel);
      node.removeEventListener("keydown", onKeyDown);
    },
  };
};
