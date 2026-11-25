<script lang="ts">
  // One stop of the signal path: the module's icon in its own colour, a switch, a short name and
  // a live indicator, with an arrow to the next stop. A bypassed module turns into a hatched
  // pale tile, still readable. Selecting and reordering are handled by the strip around it.
  import { chain, moduleVisual } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Icon, hueStyle, press } from "$lib/ui";
  import ModuleSwitch from "../controls/ModuleSwitch.svelte";
  import { switchModule } from "../module-actions";
  import TileActivity from "./TileActivity.svelte";

  interface Props {
    moduleId: string;
    selected: boolean;
    /** Fixed tiles (echo canceller, input, output) cannot be dragged. */
    fixed: boolean;
    /** Draw the arrow to the next stop, and animate it while signal flows through. */
    link: "none" | "idle" | "flowing";
  }

  const ICON_SIZE = 22;

  let { moduleId, selected, fixed, link }: Props = $props();

  const visual = $derived(moduleVisual(moduleId));
  const enabled = $derived(chain.moduleEnabled(moduleId) !== false);
  /** A fixed tile without a switch is a plain button; a switch cannot be nested in a button. */
  const asButton = $derived(fixed && chain.moduleEnabled(moduleId) === null);
</script>

<svelte:element
  this={asButton ? "button" : "div"}
  type={asButton ? "button" : undefined}
  class={["tile slab", enabled ? "on" : "off", selected && "selected"]}
  style={hueStyle(visual.hue)}
  data-module={moduleId}
  aria-pressed={asButton ? selected : undefined}
  aria-label={asButton ? t(`home.chain.short.${moduleId}`) : undefined}
  use:press
>
  <span class="top">
    <Icon name={visual.icon} size={ICON_SIZE} />
    <ModuleSwitch {moduleId} size="sm" onchange={(on) => switchModule(moduleId, on)} />
  </span>
  <span class="name display-sm">{t(`home.chain.short.${moduleId}`)}</span>
  <TileActivity {moduleId} {enabled} />
  {#if link !== "none"}
    <span class={["link", link]} aria-hidden="true">
      <svg viewBox="0 0 24 12" width="100%" height="12">
        <line class="flow" x1="3" y1="6" x2="17.5" y2="6" />
        <path d="M16.5 2 L21 6 L16.5 10" />
      </svg>
    </span>
  {/if}
</svelte:element>

<style>
  .tile {
    --lift: var(--lift-2);
    --tile-width: 90px;
    position: relative;
    display: grid;
    gap: var(--s-2);
    align-content: space-between;
    width: var(--tile-width);
    min-height: 100px;
    padding: var(--s-3) 7px;
    border-radius: var(--r-md);
    background: var(--c);
    color: var(--on-c);
    text-align: left;
    translate: 0 0;
    transition:
      translate var(--dur-3) var(--ease-spring),
      transform var(--dur-3) var(--ease-spring),
      box-shadow var(--dur-3) var(--ease-spring),
      background-color var(--dur-2) var(--ease-out),
      color var(--dur-2) var(--ease-out);
  }

  /* The selected tile rises off its shadow and grows a notch that points at the editor below. */
  .selected {
    --lift: var(--lift-3);
    translate: 0 -3px;
  }

  .selected::after {
    content: "";
    position: absolute;
    left: 50%;
    top: calc(100% + var(--lift-3));
    width: 16px;
    height: 9px;
    background: var(--c);
    clip-path: polygon(0 0, 100% 0, 50% 100%);
    transform: translateX(-50%);
  }

  .off {
    --shade: color-mix(in srgb, var(--c) 30%, var(--c-soft));
    background-color: var(--c-soft);
    background-image: repeating-linear-gradient(
      135deg,
      transparent 0 5px,
      color-mix(in srgb, var(--ink) 12%, transparent) 5px 8px
    );
    color: var(--ink);
  }

  .off.selected::after {
    background: var(--c-soft);
  }

  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--s-1);
    min-height: 24px;
  }

  .name {
    /* Padding above the capitals keeps accents clear of the ellipsis box. */
    padding-top: 0.3em;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 0.72rem;
    letter-spacing: 0.01em;
  }

  .link {
    position: absolute;
    top: 50%;
    left: 100%;
    display: grid;
    place-items: center;
    width: var(--strip-gap, 24px);
    height: 12px;
    margin-top: -6px;
    color: var(--ink-soft);
    pointer-events: none;
  }

  .link svg {
    overflow: visible;
  }

  .link path,
  .link line {
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .flow {
    stroke-dasharray: 2 2.5;
  }

  .flowing {
    color: var(--ink);
  }

  .flowing .flow {
    animation: signal-flow var(--dur-loop) linear infinite;
  }

  @keyframes signal-flow {
    to {
      stroke-dashoffset: -9;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    :global(:root:not([data-motion="full"])) .flowing .flow {
      animation: none;
    }
  }

  :global(:root[data-motion="reduced"]) .flowing .flow {
    animation: none;
  }
</style>
