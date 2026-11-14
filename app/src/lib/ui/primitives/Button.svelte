<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLButtonAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import Icon from "../icons/Icon.svelte";
  import type { IconName } from "../icons/shapes";
  import { press } from "../motion";
  import Spinner from "./Spinner.svelte";

  type Variant = "solid" | "soft" | "ghost" | "transport";
  type Size = "sm" | "md" | "lg";

  interface Props extends Omit<HTMLButtonAttributes, "children"> {
    variant?: Variant;
    hue?: Hue;
    size?: Size;
    /** Leading icon; the only content of a `transport` button. */
    icon?: IconName;
    iconEnd?: IconName;
    ref?: HTMLButtonElement;
    loading?: boolean;
    /** Stretch to the full width of the container. */
    block?: boolean;
    children?: Snippet;
  }

  const ICON_SIZE: Record<Size, number> = { sm: 16, md: 20, lg: 24 };
  const TRANSPORT_ICON_SIZE: Record<Size, number> = { sm: 20, md: 26, lg: 32 };

  let {
    variant = "solid",
    hue = "accent",
    size = "md",
    icon,
    iconEnd,
    ref = $bindable(),
    loading = false,
    block = false,
    disabled = false,
    type = "button",
    class: className,
    style,
    onclick,
    children,
    ...rest
  }: Props = $props();

  const iconSize = $derived((variant === "transport" ? TRANSPORT_ICON_SIZE : ICON_SIZE)[size]);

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
  class={["btn", variant, size, variant !== "ghost" && "slab", block && "block", disabled && "hatched", className]}
  style="{hueStyle(hue)}{style ?? ''}"
  {disabled}
  aria-busy={loading || undefined}
  aria-disabled={loading || undefined}
  onclick={handleClick}
  use:press
  {...rest}
>
  {#if loading}
    <Spinner size={iconSize} />
  {:else if icon}
    <Icon name={icon} size={iconSize} />
  {/if}
  {#if children && variant !== "transport"}
    <span class="label">{@render children()}</span>
  {/if}
  {#if iconEnd && variant !== "transport"}
    <Icon name={iconEnd} size={iconSize} />
  {/if}
</button>

<style>
  .btn {
    --height: var(--ctl-md);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: var(--s-2);
    min-height: var(--height);
    padding: 0 var(--s-4);
    border-radius: var(--r-pill);
    font-family: var(--font-display);
    font-stretch: var(--display-stretch);
    font-size: var(--fs-md);
    font-weight: 700;
    letter-spacing: var(--display-tracking);
    line-height: 1;
    text-transform: uppercase;
    white-space: nowrap;
    text-align: center;
    position: relative;
  }

  .sm {
    --height: var(--ctl-sm);
    padding: 0 var(--s-3);
    font-size: var(--fs-sm);
  }

  .lg {
    --height: var(--ctl-lg);
    padding: 0 var(--s-5);
    font-size: var(--fs-lg);
  }

  .block {
    display: flex;
    width: 100%;
  }

  .label {
    /* Display faces include extra descender space; trim to cap/baseline for vertical centring. */
    text-box: trim-both cap alphabetic;
  }

  .solid,
  .transport {
    background: var(--c);
    color: var(--on-c);
  }

  .soft {
    --shade: var(--c-soft-shade, color-mix(in srgb, var(--c) 40%, var(--c-soft)));
    background: var(--c-soft);
    color: var(--ink);
  }

  .transport {
    width: calc(var(--height) * 1.25);
    min-height: calc(var(--height) * 1.25);
    padding: 0;
    border-radius: var(--r-md);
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

  .ghost[data-pressed="true"] {
    transform: scale(0.96);
  }

  .btn:disabled {
    cursor: not-allowed;
  }

  .btn[aria-busy="true"] {
    cursor: progress;
  }
</style>
