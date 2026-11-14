<script lang="ts">
  import type { HTMLButtonAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import Icon from "../icons/Icon.svelte";
  import type { IconName } from "../icons/shapes";
  import type { Placement } from "../layer/position";
  import { press } from "../motion";
  import Spinner from "./Spinner.svelte";
  import { tooltip } from "./tooltip-state.svelte";

  type Variant = "solid" | "soft" | "ghost";
  type Size = "sm" | "md" | "lg";

  interface Props extends Omit<HTMLButtonAttributes, "children" | "aria-label"> {
    icon: IconName;
    /** Required accessible name; also shown as the tooltip. */
    label: string;
    variant?: Variant;
    hue?: Hue;
    size?: Size;
    /** Toggle state: renders `aria-pressed` and the active look. */
    pressed?: boolean;
    ref?: HTMLButtonElement;
    loading?: boolean;
    /** Show the label as a tooltip (true), at a given placement, or not at all (false). */
    tooltip?: boolean | Placement;
    /** Keyboard shortcut hint shown as a key cap in the tooltip. */
    shortcut?: string;
  }

  const ICON_SIZE: Record<Size, number> = { sm: 16, md: 20, lg: 24 };

  let {
    icon,
    label,
    variant = "soft",
    hue = "accent",
    size = "md",
    pressed,
    ref = $bindable(),
    loading = false,
    tooltip: tooltipSetting = true,
    shortcut,
    disabled = false,
    type = "button",
    class: className,
    style,
    onclick,
    ...rest
  }: Props = $props();

  const placement = $derived(typeof tooltipSetting === "string" ? tooltipSetting : "top");

  function handleClick(event: MouseEvent & { currentTarget: EventTarget & HTMLButtonElement }) {
    if (loading) {
      event.preventDefault();
      return;
    }
    onclick?.(event);
  }
</script>

<button
  bind:this={ref}
  {type}
  class={["icon-btn", variant, size, variant !== "ghost" && "slab", pressed && "on", disabled && "hatched", className]}
  style="{hueStyle(hue)}{style ?? ''}"
  {disabled}
  aria-label={label}
  aria-pressed={pressed}
  aria-busy={loading || undefined}
  aria-disabled={loading || undefined}
  onclick={handleClick}
  use:press
  use:tooltip={{ text: label, shortcut, placement, disabled: tooltipSetting === false }}
  {...rest}
>
  {#if loading}
    <Spinner size={ICON_SIZE[size]} />
  {:else}
    <Icon name={icon} size={ICON_SIZE[size]} />
  {/if}
</button>

<style>
  .icon-btn {
    --size: var(--ctl-md);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: none;
    width: var(--size);
    height: var(--size);
    border-radius: var(--r-pill);
  }

  .sm {
    --size: var(--ctl-sm);
  }

  .lg {
    --size: var(--ctl-lg);
  }

  .solid {
    background: var(--c);
    color: var(--on-c);
  }

  .soft {
    --shade: var(--c-soft-shade, color-mix(in srgb, var(--c) 40%, var(--c-soft)));
    background: var(--c-soft);
    color: var(--ink);
  }

  /* A pressed toggle fills with its hue. */
  .soft.on {
    --shade: var(--c-deep);
    background: var(--c);
    color: var(--on-c);
  }

  .ghost {
    background: transparent;
    color: var(--ink);
    transition:
      background-color var(--dur-2) var(--ease-out),
      transform var(--dur-3) var(--ease-spring);
  }

  .ghost:hover:not(:disabled) {
    background: var(--c-soft);
  }

  .ghost.on {
    background: var(--c);
    color: var(--on-c);
  }

  .ghost[data-pressed="true"] {
    transform: scale(0.92);
  }
</style>
