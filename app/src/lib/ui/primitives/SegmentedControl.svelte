<script lang="ts">
  import type { HTMLAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import Icon from "../icons/Icon.svelte";
  import type { IconName } from "../icons/shapes";
  import { press } from "../motion";
  import { trackActive } from "./indicator";
  import { targetIndex } from "./roving";
  import { tooltip } from "./tooltip-state.svelte";

  export interface SegmentOption {
    value: string;
    label: string;
    icon?: IconName;
    disabled?: boolean;
  }

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children" | "onchange"> {
    value?: string | null;
    options: SegmentOption[];
    hue?: Hue;
    size?: "sm" | "md";
    /** Show only icons; the label becomes the accessible name and tooltip. */
    iconOnly?: boolean;
    block?: boolean;
    disabled?: boolean;
    onchange?: (value: string) => void;
  }

  const ICON_SIZE = { sm: 16, md: 18 } as const;

  let {
    value = $bindable(null),
    options,
    hue = "accent",
    size = "md",
    iconOnly = false,
    block = false,
    disabled = false,
    class: className,
    style,
    onchange,
    ...rest
  }: Props = $props();

  const buttons: HTMLButtonElement[] = [];
  const items = $derived(options.map((item) => ({ disabled: disabled || item.disabled })));
  const tabbable = $derived.by(() => {
    const selected = options.findIndex((item) => item.value === value && !item.disabled);
    return selected >= 0 ? selected : items.findIndex((item) => !item.disabled);
  });

  function select(index: number) {
    const next = options[index];
    if (!next || items[index].disabled) return;
    value = next.value;
    onchange?.(next.value);
  }

  function onkeydown(event: KeyboardEvent, index: number) {
    const target = targetIndex(event, items, index, "both");
    if (target === null || target < 0) return;
    event.preventDefault();
    select(target);
    buttons[target]?.focus();
  }
</script>

<div
  role="radiogroup"
  aria-disabled={disabled || undefined}
  class={["segmented", size, block && "block", disabled && "disabled", className]}
  style="{hueStyle(hue)}{style ?? ''}"
  use:trackActive={'[aria-checked="true"]'}
  {...rest}
>
  <span class="indicator" aria-hidden="true"></span>
  {#each options as item, index (item.value)}
    <button
      bind:this={buttons[index]}
      type="button"
      role="radio"
      class="segment"
      aria-checked={item.value === value}
      aria-label={iconOnly ? item.label : undefined}
      tabindex={index === tabbable ? 0 : -1}
      disabled={items[index].disabled}
      onclick={() => select(index)}
      onkeydown={(event) => onkeydown(event, index)}
      use:press
      use:tooltip={{ text: item.label, disabled: !iconOnly }}
    >
      {#if item.icon}<Icon name={item.icon} size={ICON_SIZE[size]} />{/if}
      {#if !iconOnly}<span class="text">{item.label}</span>{/if}
    </button>
  {/each}
</div>

<style>
  .segmented {
    --height: var(--ctl-md);
    --inset: 4px;
    position: relative;
    display: inline-flex;
    padding: var(--inset);
    border-radius: var(--r-pill);
    background: var(--sunken);
    color: var(--on-sunken-soft);
    box-shadow: 0 var(--lift-1) 0 var(--shadow-color);
  }

  .block {
    display: flex;
    width: 100%;
  }

  .indicator {
    position: absolute;
    top: var(--inset);
    left: 0;
    width: var(--ind-w, 0);
    /* Shorter by its own hard shadow, so face plus shadow sit centred in the track. */
    height: calc(100% - var(--inset) * 2 - var(--lift-1));
    translate: var(--ind-x, 0) 0;
    border-radius: var(--r-pill);
    background: var(--c);
    box-shadow: 0 var(--lift-1) 0 var(--c-deep);
    pointer-events: none;
  }

  .segmented[data-indicator="ready"] .indicator {
    transition:
      translate var(--dur-3) var(--ease-spring),
      width var(--dur-3) var(--ease-spring),
      background-color var(--dur-2) var(--ease-out);
  }

  .segmented[data-indicator-visible="false"] .indicator {
    visibility: hidden;
  }

  .segment {
    position: relative;
    display: inline-flex;
    flex: 1 1 auto;
    align-items: center;
    justify-content: center;
    gap: var(--s-2);
    min-width: var(--height);
    height: calc(var(--height) - var(--inset) * 2);
    padding: 0 var(--s-4);
    border-radius: var(--r-pill);
    font-family: var(--font-display);
    font-stretch: var(--display-stretch);
    font-size: var(--fs-md);
    font-weight: 700;
    letter-spacing: var(--display-tracking);
    text-transform: uppercase;
    white-space: nowrap;
    transition: color var(--dur-2) var(--ease-out);
  }

  .sm .segment {
    padding: 0 var(--s-3);
    font-size: var(--fs-sm);
  }

  .segment:hover:not(:disabled):not([aria-checked="true"]) {
    color: var(--on-sunken);
  }

  .segment[aria-checked="true"] {
    color: var(--on-c);
  }

  /* The selected block sits half its hard shadow higher; its icon and label rise with it so
   * they stay centred on the coloured face. */
  .segment > :global(*) {
    transition: translate var(--dur-2) var(--ease-out);
  }

  .segment[aria-checked="true"] > :global(*) {
    translate: 0 calc(var(--lift-1) / -2);
  }

  .segment:disabled {
    color: var(--on-sunken-soft);
    opacity: 0.45;
  }

  .text {
    line-height: 1;
    text-box: trim-both cap alphabetic;
  }
</style>
