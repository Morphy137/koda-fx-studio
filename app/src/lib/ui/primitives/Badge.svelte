<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import Icon from "../icons/Icon.svelte";
  import type { IconName } from "../icons/shapes";

  interface Props extends Omit<HTMLAttributes<HTMLSpanElement>, "children"> {
    hue?: Hue;
    variant?: "solid" | "soft";
    size?: "sm" | "md";
    icon?: IconName;
    /** Leading status dot instead of an icon. */
    dot?: boolean;
    children: Snippet;
  }

  const ICON_SIZE = { sm: 12, md: 14 } as const;

  let {
    hue = "accent",
    variant = "solid",
    size = "md",
    icon,
    dot = false,
    class: className,
    style,
    children,
    ...rest
  }: Props = $props();
</script>

<span class={["badge", variant, size, className]} style="{hueStyle(hue)}{style ?? ''}" {...rest}>
  {#if dot}<span class="dot"></span>{:else if icon}<Icon name={icon} size={ICON_SIZE[size]} />{/if}
  <span class="text">{@render children()}</span>
</span>

<style>
  .badge {
    display: inline-flex;
    align-items: center;
    gap: var(--s-1);
    height: 24px;
    padding: 0 var(--s-3);
    border-radius: var(--r-pill);
    font-family: var(--font-display);
    font-stretch: var(--display-stretch);
    font-size: var(--fs-sm);
    font-weight: 700;
    letter-spacing: var(--display-tracking);
    text-transform: uppercase;
    white-space: nowrap;
  }

  .sm {
    height: 20px;
    padding: 0 var(--s-2);
    font-size: var(--fs-xs);
  }

  .solid {
    background: var(--c);
    color: var(--on-c);
  }

  .soft {
    background: var(--c-soft);
    color: var(--ink);
  }

  .dot {
    width: 8px;
    height: 8px;
    border-radius: var(--r-pill);
    background: currentColor;
  }

  .soft .dot {
    background: var(--c);
  }

  .text {
    line-height: 1;
    text-box: trim-both cap alphabetic;
  }
</style>
