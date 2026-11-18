<script lang="ts">
  import type { HTMLAnchorAttributes, HTMLButtonAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import Icon from "../icons/Icon.svelte";
  import type { IconName } from "../icons/shapes";
  import { press } from "../motion";
  import { tooltip } from "./tooltip-state.svelte";

  interface Props extends Omit<HTMLButtonAttributes & HTMLAnchorAttributes, "children"> {
    icon: IconName;
    label: string;
    active?: boolean;
    /** Icon-only mode; the label becomes a tooltip. */
    collapsed?: boolean;
    hue?: Hue;
    /** Count or marker shown at the end (expanded) or as a dot (collapsed). */
    badge?: string | number;
    /** Keyboard shortcut hint shown as a key cap in the collapsed-mode tooltip. */
    shortcut?: string;
  }

  const ICON_SIZE = 24;

  let {
    icon,
    label,
    active = false,
    collapsed = false,
    hue = "accent",
    badge,
    shortcut,
    href,
    class: className,
    style,
    ...rest
  }: Props = $props();
</script>

<svelte:element
  this={href ? "a" : "button"}
  {href}
  type={href ? undefined : "button"}
  class={["item", active && "active", collapsed && "collapsed", className]}
  style="{hueStyle(hue)}{style ?? ''}"
  aria-current={active ? "page" : undefined}
  aria-label={collapsed ? label : undefined}
  use:press
  use:tooltip={{ text: label, shortcut, placement: "right", disabled: !collapsed }}
  {...rest}
>
  <span class="indicator" aria-hidden="true"></span>
  <span class="icon"><Icon name={icon} size={ICON_SIZE} /></span>
  <span class="label display-sm" aria-hidden={collapsed || undefined}>{label}</span>
  {#if badge !== undefined}
    {#if collapsed}
      <span class="dot" aria-hidden="true"></span>
    {:else}
      <span class="badge">{badge}</span>
    {/if}
  {/if}
</svelte:element>

<style>
  .item {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--s-3);
    width: 100%;
    /* The hidden label must not hold a collapsed rail open. */
    min-width: 0;
    min-height: 52px;
    padding: 0 var(--s-4);
    border-radius: var(--r-lg);
    color: var(--ink-soft);
    text-align: left;
    transition: color var(--dur-2) var(--ease-out);
  }

  /* Collapsing keeps the same layout, so the icon never moves while the rail's width animates:
   * the inline padding already centres the icon in the collapsed rail, and the label only fades. */
  .collapsed .label {
    opacity: 0;
    text-overflow: clip;
  }

  /* The raised block behind the active entry grows in from the left with a spring. */
  .indicator {
    position: absolute;
    inset: 0;
    border-radius: inherit;
    background: var(--c);
    box-shadow: 0 var(--lift-2) 0 var(--c-deep);
    opacity: 0;
    transform: scale(0.82, 0.9);
    transform-origin: left center;
    transition:
      opacity var(--dur-2) var(--ease-out),
      transform var(--dur-3) var(--ease-spring);
  }

  .active .indicator {
    opacity: 1;
    transform: none;
  }

  .item:hover:not(.active) {
    color: var(--ink);
  }

  .item:hover:not(.active) .indicator {
    opacity: 0.18;
    transform: none;
    box-shadow: none;
  }

  .active {
    color: var(--on-c);
  }

  .item[data-pressed="true"] .icon,
  .item[data-pressed="true"] .label {
    transform: translateY(var(--lift-1));
  }

  .icon,
  .label,
  .badge,
  .dot {
    position: relative;
  }

  .icon {
    display: grid;
    flex: none;
    transition: transform var(--dur-3) var(--ease-spring);
  }

  .label {
    flex: 1;
    min-width: 0;
    /* Leave headroom for uppercase accents so overflow: hidden does not clip them. */
    padding-top: 0.3em;
    margin-top: -0.3em;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--fs-lg);
    line-height: 1;
    text-box: trim-both cap alphabetic;
    transition:
      transform var(--dur-3) var(--ease-spring),
      opacity var(--dur-2) var(--ease-out);
  }

  .badge {
    min-width: 22px;
    padding: 2px 7px;
    border-radius: var(--r-pill);
    background: color-mix(in srgb, currentColor 22%, transparent);
    font-size: var(--fs-xs);
    font-weight: 700;
    text-align: center;
  }

  .dot {
    position: absolute;
    top: 12px;
    right: 14px;
    width: 10px;
    height: 10px;
    border-radius: var(--r-pill);
    background: var(--danger);
  }
</style>
