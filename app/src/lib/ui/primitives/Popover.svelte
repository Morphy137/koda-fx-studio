<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";
  import { focusTrap } from "../layer/focus";
  import { floating, type Anchor } from "../layer/floating";
  import { layer, portal, type DismissReason } from "../layer/layers";
  import type { Placement } from "../layer/position";
  import { popIn } from "../motion";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children" | "onclose"> {
    open?: boolean;
    /** The trigger element (or a screen point); clicking the trigger never counts as "outside". */
    anchor: Anchor | null;
    placement?: Placement;
    offset?: number;
    matchWidth?: boolean;
    /** Draws a pointer towards the anchor. */
    arrow?: boolean;
    /** Accessible name of the dialog. */
    label?: string;
    onclose?: (reason: DismissReason) => void;
    children: Snippet;
  }

  const DEFAULT_OFFSET = 12;
  /** Matches `--arrow-inset` below: the --r-lg corner radius (20px) plus half the arrow's diagonal. */
  const ARROW_INSET = 31;

  let {
    open = $bindable(false),
    anchor,
    placement = "bottom-start",
    offset = DEFAULT_OFFSET,
    matchWidth = false,
    arrow = false,
    label,
    onclose,
    class: className,
    children,
    ...rest
  }: Props = $props();

  const anchorElement = $derived(anchor instanceof HTMLElement ? anchor : null);
  let panel: HTMLDivElement | undefined = $state();
  let restoreFocusOnDestroy = false;

  $effect(() => {
    if (open) restoreFocusOnDestroy = false;
  });

  function dismiss(reason: DismissReason) {
    const hadFocus = panel?.contains(document.activeElement) ?? false;
    // Outside clicks intentionally move focus elsewhere; only Escape or internal dismissal returns to anchor.
    restoreFocusOnDestroy = reason === "escape";
    open = false;
    onclose?.(reason);
    if (reason === "escape" && hadFocus) anchorElement?.focus({ preventScroll: true });
  }
</script>

{#if open}
  <div
    bind:this={panel}
    role="dialog"
    aria-label={label}
    tabindex="-1"
    class={["popover", arrow && "has-arrow", className]}
    use:portal
    use:floating={{ anchor, placement, offset, matchWidth, arrowInset: arrow ? ARROW_INSET : 0 }}
    use:layer={{ kind: "popover", anchor: anchorElement, onDismiss: dismiss }}
    use:focusTrap={{ restoreFocus: () => restoreFocusOnDestroy }}
    transition:popIn
    {...rest}
  >
    {@render children()}
    {#if arrow}<span class="arrow" aria-hidden="true"></span>{/if}
  </div>
{/if}

<style>
  .popover {
    max-width: min(420px, calc(100vw - var(--s-5)));
    max-height: var(--available, 80vh);
    padding: var(--s-4);
    border-radius: var(--r-lg);
    background: var(--surface-2);
    color: var(--ink);
    box-shadow: var(--shadow-pop);
    overflow: auto;
    user-select: text;
  }

  .has-arrow {
    overflow: visible;
  }

  .popover[data-side="top"] {
    transform-origin: bottom center;
  }

  .popover[data-side="bottom"] {
    transform-origin: top center;
  }

  .popover[data-side="left"] {
    transform-origin: right center;
  }

  .popover[data-side="right"] {
    transform-origin: left center;
  }

  .arrow {
    /* Closest the arrow's centre may get to a corner: past the corner radius plus half the
       rotated square's diagonal, so it always joins a straight edge and never the curve. */
    --arrow-inset: calc(var(--r-lg) + 11px);
    position: absolute;
    width: 14px;
    height: 14px;
    border-radius: 3px;
    background: var(--surface-2);
    transform: translate(-50%, -50%) rotate(45deg);
  }

  .popover[data-side="top"] .arrow {
    left: clamp(var(--arrow-inset), var(--arrow-x), calc(100% - var(--arrow-inset)));
    top: 100%;
  }

  .popover[data-side="bottom"] .arrow {
    left: clamp(var(--arrow-inset), var(--arrow-x), calc(100% - var(--arrow-inset)));
    top: 0;
  }

  .popover[data-side="left"] .arrow {
    left: 100%;
    top: clamp(var(--arrow-inset), var(--arrow-y), calc(100% - var(--arrow-inset)));
  }

  .popover[data-side="right"] .arrow {
    left: 0;
    top: clamp(var(--arrow-inset), var(--arrow-y), calc(100% - var(--arrow-inset)));
  }
</style>
