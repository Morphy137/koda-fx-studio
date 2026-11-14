<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import Icon from "../icons/Icon.svelte";
  import type { IconName } from "../icons/shapes";
  import { press } from "../motion";

  interface Props extends Omit<HTMLAttributes<HTMLSpanElement>, "children" | "onclick"> {
    hue?: Hue;
    icon?: IconName;
    /** Toggle chip: renders a button with `aria-pressed`. */
    selectable?: boolean;
    selected?: boolean;
    /** Shows a remove button; `removeLabel` is its accessible name. */
    removable?: boolean;
    removeLabel?: string;
    disabled?: boolean;
    onclick?: (event: MouseEvent) => void;
    onremove?: () => void;
    children: Snippet;
  }

  const ICON_SIZE = 16;
  const REMOVE_ICON_SIZE = 14;

  let {
    hue = "accent",
    icon,
    selectable = false,
    selected = $bindable(false),
    removable = false,
    removeLabel,
    disabled = false,
    class: className,
    style,
    onclick,
    onremove,
    children,
    ...rest
  }: Props = $props();

  const interactive = $derived(selectable || Boolean(onclick));

  function activate(event: MouseEvent) {
    if (selectable) selected = !selected;
    onclick?.(event);
  }
</script>

{#snippet content()}
  {#if icon}<Icon name={icon} size={ICON_SIZE} />{/if}
  <span class="text">{@render children()}</span>
{/snippet}

<span
  class={["chip", "slab", selectable && selected && "on", removable && "has-remove", disabled && "hatched", className]}
  style="{hueStyle(hue)}{style ?? ''}"
  {...rest}
>
  {#if interactive}
    <button
      type="button"
      class="main"
      aria-pressed={selectable ? selected : undefined}
      {disabled}
      onclick={activate}
      use:press
    >
      {@render content()}
    </button>
  {:else}
    <span class="main">{@render content()}</span>
  {/if}
  {#if removable}
    <button type="button" class="remove" aria-label={removeLabel} {disabled} onclick={() => onremove?.()}>
      <Icon name="close" size={REMOVE_ICON_SIZE} />
    </button>
  {/if}
</span>

<style>
  .chip {
    --lift: var(--lift-1);
    --shade: var(--c-soft-shade, color-mix(in srgb, var(--c) 40%, var(--c-soft)));
    display: inline-flex;
    align-items: center;
    min-height: var(--ctl-sm);
    border-radius: var(--r-pill);
    background: var(--c-soft);
    color: var(--ink);
    font-size: var(--fs-md);
    white-space: nowrap;
  }

  .chip.on {
    --shade: var(--c-deep);
    background: var(--c);
    color: var(--on-c);
  }

  .main {
    display: inline-flex;
    align-items: center;
    gap: var(--s-2);
    align-self: stretch;
    padding: 0 var(--s-4);
    border-radius: var(--r-pill);
  }

  .has-remove .main {
    padding-right: var(--s-1);
  }

  .remove {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    margin-right: var(--s-2);
    border-radius: var(--r-pill);
    transition: background-color var(--dur-2) var(--ease-out);
  }

  .remove:hover {
    background: color-mix(in srgb, currentColor 20%, transparent);
  }

  button.main {
    cursor: pointer;
  }

  .text {
    padding-top: 1px;
  }
</style>
