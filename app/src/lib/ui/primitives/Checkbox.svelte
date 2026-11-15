<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLButtonAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import Icon from "../icons/Icon.svelte";
  import { press } from "../motion";

  interface Props extends Omit<HTMLButtonAttributes, "children" | "onchange" | "role"> {
    checked?: boolean;
    /** Shows the mixed state; the next click sets `checked` to true. */
    indeterminate?: boolean;
    hue?: Hue;
    label?: string;
    onchange?: (checked: boolean) => void;
    children?: Snippet;
  }

  const CHECK_SIZE = 16;

  let {
    checked = $bindable(false),
    indeterminate = $bindable(false),
    hue = "accent",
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

  const filled = $derived(checked || indeterminate);

  function toggle(event: MouseEvent & { currentTarget: EventTarget & HTMLButtonElement }) {
    onclick?.(event);
    if (event.defaultPrevented || disabled) return;
    checked = indeterminate ? true : !checked;
    indeterminate = false;
    onchange?.(checked);
  }
</script>

<button
  {type}
  role="checkbox"
  aria-checked={indeterminate ? "mixed" : checked}
  class={["checkbox", className]}
  style="{hueStyle(hue)}{style ?? ''}"
  {disabled}
  onclick={toggle}
  use:press
  {...rest}
>
  <span class={["box", "slab", filled && "filled", disabled && "hatched"]}>
    <span class="mark">
      <Icon name={indeterminate ? "minus" : "check"} size={CHECK_SIZE} />
    </span>
  </span>
  {#if children}
    <span class="text">{@render children()}</span>
  {:else if label}
    <span class="text">{label}</span>
  {/if}
</button>

<style>
  .checkbox {
    display: inline-flex;
    align-items: center;
    gap: var(--s-3);
    min-height: var(--ctl-sm);
    border-radius: var(--r-sm);
  }

  .box {
    --lift: var(--lift-1);
    display: grid;
    place-items: center;
    flex: none;
    width: 24px;
    height: 24px;
    border-radius: var(--r-xs);
    background: var(--track-off);
    --shade: var(--shadow-color);
    color: var(--on-c);
  }

  .box.filled {
    background: var(--c);
    --shade: var(--c-deep);
  }

  .mark {
    display: grid;
    transform: scale(0);
    transition: transform var(--dur-3) var(--ease-spring);
  }

  .filled .mark {
    transform: scale(1);
  }

  .checkbox[data-pressed="true"] .box {
    --push: 1;
  }

  .checkbox:focus-visible {
    box-shadow: var(--focus-ring);
  }

  .text {
    font-size: var(--fs-md);
    text-align: left;
  }
</style>
