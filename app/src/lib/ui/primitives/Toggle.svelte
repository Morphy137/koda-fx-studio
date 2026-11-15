<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLButtonAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import { press } from "../motion";

  interface Props extends Omit<HTMLButtonAttributes, "children" | "onchange" | "role"> {
    checked?: boolean;
    hue?: Hue;
    size?: "sm" | "md";
    /** Visible text beside the switch (clicking it toggles). */
    label?: string;
    onchange?: (checked: boolean) => void;
    children?: Snippet;
  }

  let {
    checked = $bindable(false),
    hue = "accent",
    size = "md",
    label,
    disabled = false,
    type = "button",
    class: className,
    style,
    onclick,
    onchange,
    children,
    ...rest
  }: Props = $props();

  function toggle(event: MouseEvent & { currentTarget: EventTarget & HTMLButtonElement }) {
    onclick?.(event);
    if (event.defaultPrevented || disabled) return;
    checked = !checked;
    onchange?.(checked);
  }
</script>

<button
  {type}
  role="switch"
  aria-checked={checked}
  class={["toggle", size, className]}
  style="{hueStyle(hue)}{style ?? ''}"
  {disabled}
  onclick={toggle}
  use:press
  {...rest}
>
  <span class={["track", disabled && "hatched"]} data-on={checked}>
    <span class="thumb"></span>
  </span>
  {#if children}
    <span class="text">{@render children()}</span>
  {:else if label}
    <span class="text">{label}</span>
  {/if}
</button>

<style>
  .toggle {
    --track-w: 52px;
    --track-h: 30px;
    --pad: 4px;
    --thumb-size: calc(var(--track-h) - var(--pad) * 2);
    --travel: calc(var(--track-w) - var(--thumb-size) - var(--pad) * 2);
    display: inline-flex;
    align-items: center;
    gap: var(--s-3);
    min-height: var(--ctl-sm);
    border-radius: var(--r-pill);
  }

  .sm {
    --track-w: 40px;
    --track-h: 24px;
    --pad: 3px;
  }

  .track {
    position: relative;
    flex: none;
    width: var(--track-w);
    height: var(--track-h);
    border-radius: var(--r-pill);
    background: var(--track);
    box-shadow: 0 var(--lift-1) 0 var(--shadow-color);
    transition:
      background-color var(--dur-3) var(--ease-out),
      box-shadow var(--dur-3) var(--ease-out);
  }

  .track[data-on="true"] {
    background: var(--c);
    box-shadow: 0 var(--lift-1) 0 var(--c-deep);
  }

  .thumb {
    --thumb-lift: var(--lift-1);
    position: absolute;
    top: 50%;
    left: var(--pad);
    width: var(--thumb-size);
    height: var(--thumb-size);
    /* Centre thumb face plus its hard bottom shadow as a single block inside the track. */
    margin-top: calc((var(--thumb-size) + var(--thumb-lift)) / -2);
    border-radius: var(--r-pill);
    background: var(--thumb);
    box-shadow: 0 var(--thumb-lift) 0 var(--thumb-deep);
    transform-origin: left center;
    transition: transform var(--dur-3) var(--ease-spring);
  }

  [data-on="true"] .thumb {
    transform: translateX(var(--travel));
    transform-origin: right center;
  }

  /* Squash and stretch while held. */
  .toggle[data-pressed="true"] .thumb {
    transform: scaleX(1.3);
  }

  .toggle[data-pressed="true"] [data-on="true"] .thumb {
    transform: translateX(var(--travel)) scaleX(1.3);
  }

  .toggle:focus-visible {
    box-shadow: var(--focus-ring);
  }

  .toggle:disabled .thumb {
    --thumb-lift: 0px;
    background: var(--thumb-deep);
    box-shadow: none;
  }

  .text {
    font-size: var(--fs-md);
    text-align: left;
  }
</style>
