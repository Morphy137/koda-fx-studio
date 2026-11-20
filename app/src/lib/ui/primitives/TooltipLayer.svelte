<script lang="ts">
  import { floating } from "../layer/floating";
  import { layer } from "../layer/layers";
  import { popIn } from "../motion";
  import Kbd from "./Kbd.svelte";
  import { activeTooltip, TOOLTIP_ID } from "./tooltip-state.svelte";

  const GAP_PX = 10;
  const ENTER_SCALE = 0.9;
</script>

{#if activeTooltip.current}
  {@const tip = activeTooltip.current}
  <div
    id={TOOLTIP_ID}
    class="tooltip"
    role="tooltip"
    use:floating={{ anchor: tip.anchor, placement: tip.placement, offset: GAP_PX }}
    use:layer={{ kind: "tooltip", dismissOnOutside: false, dismissOnEscape: false }}
    transition:popIn={{ scale: ENTER_SCALE }}
  >
    {tip.text}
    {#if tip.shortcut}<Kbd class="shortcut">{tip.shortcut}</Kbd>{/if}
    <span class="arrow" aria-hidden="true"></span>
  </div>
{/if}

<style>
  .tooltip {
    --arrow-size: 10px;
    max-width: 280px;
    padding: var(--s-2) var(--s-3);
    border-radius: var(--r-sm);
    background: var(--sunken);
    color: var(--on-sunken);
    box-shadow: 0 var(--lift-1) 0 var(--shadow-color);
    font-size: var(--fs-sm);
    line-height: 1.3;
    pointer-events: none;
    user-select: none;
    width: max-content;
  }

  .tooltip :global(.shortcut) {
    margin-inline-start: var(--s-2);
    vertical-align: middle;
    min-width: 22px;
    height: 22px;
    padding: 0 var(--s-1);
    box-shadow:
      inset 0 0 0 1px color-mix(in oklab, var(--on-sunken) 20%, transparent),
      0 var(--lift-1) 0 var(--sunken-deep);
  }

  .tooltip:global([data-side="top"]) {
    transform-origin: bottom center;
  }

  .tooltip:global([data-side="bottom"]) {
    transform-origin: top center;
  }

  .tooltip:global([data-side="left"]) {
    transform-origin: right center;
  }

  .tooltip:global([data-side="right"]) {
    transform-origin: left center;
  }

  .arrow {
    position: absolute;
    width: var(--arrow-size);
    height: var(--arrow-size);
    background: var(--sunken);
    border-radius: 2px;
    transform: translate(-50%, -50%) rotate(45deg);
  }

  .tooltip:global([data-side="top"]) .arrow {
    left: clamp(var(--s-3), var(--arrow-x), calc(100% - var(--s-3)));
    top: 100%;
  }

  .tooltip:global([data-side="bottom"]) .arrow {
    left: clamp(var(--s-3), var(--arrow-x), calc(100% - var(--s-3)));
    top: 0;
  }

  .tooltip:global([data-side="left"]) .arrow {
    left: 100%;
    top: clamp(var(--s-3), var(--arrow-y), calc(100% - var(--s-3)));
  }

  .tooltip:global([data-side="right"]) .arrow {
    left: 0;
    top: clamp(var(--s-3), var(--arrow-y), calc(100% - var(--s-3)));
  }
</style>
