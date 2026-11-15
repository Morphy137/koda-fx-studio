<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import { press } from "../motion";
  import { targetIndex } from "./roving";

  export interface RadioOption {
    value: string;
    label: string;
    description?: string;
    disabled?: boolean;
  }

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children" | "onchange"> {
    value?: string | null;
    options: RadioOption[];
    orientation?: "horizontal" | "vertical";
    hue?: Hue;
    disabled?: boolean;
    onchange?: (value: string) => void;
    /** Custom option content; receives the option and whether it is selected. */
    option?: Snippet<[RadioOption, boolean]>;
  }

  let {
    value = $bindable(null),
    options,
    orientation = "vertical",
    hue = "accent",
    disabled = false,
    class: className,
    style,
    onchange,
    option,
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
  aria-orientation={orientation}
  aria-disabled={disabled || undefined}
  class={["radio-group", orientation, className]}
  style="{hueStyle(hue)}{style ?? ''}"
  {...rest}
>
  {#each options as item, index (item.value)}
    {@const selected = item.value === value}
    <button
      bind:this={buttons[index]}
      type="button"
      role="radio"
      class="radio"
      aria-checked={selected}
      tabindex={index === tabbable ? 0 : -1}
      disabled={items[index].disabled}
      onclick={() => select(index)}
      onkeydown={(event) => onkeydown(event, index)}
      use:press
    >
      <span class={["dot", "slab", selected && "selected", items[index].disabled && "hatched"]}>
        <span class="core"></span>
      </span>
      {#if option}
        {@render option(item, selected)}
      {:else}
        <span class="text">
          <span class="label">{item.label}</span>
          {#if item.description}<span class="description">{item.description}</span>{/if}
        </span>
      {/if}
    </button>
  {/each}
</div>

<style>
  .radio-group {
    display: flex;
    gap: var(--s-1) var(--s-5);
  }

  .vertical {
    flex-direction: column;
  }

  .horizontal {
    flex-wrap: wrap;
  }

  .radio {
    display: inline-flex;
    align-items: flex-start;
    gap: var(--s-3);
    min-height: var(--ctl-sm);
    padding: var(--s-1) 0;
    border-radius: var(--r-sm);
  }

  .dot {
    --lift: var(--lift-1);
    --shade: var(--shadow-color);
    display: grid;
    place-items: center;
    flex: none;
    width: 24px;
    height: 24px;
    margin-top: 1px;
    border-radius: var(--r-pill);
    background: var(--track-off);
  }

  .dot.selected {
    background: var(--c);
    --shade: var(--c-deep);
  }

  .core {
    width: 10px;
    height: 10px;
    border-radius: var(--r-pill);
    background: var(--on-c);
    transform: scale(0);
    transition: transform var(--dur-3) var(--ease-spring);
  }

  .selected .core {
    transform: scale(1);
  }

  .radio[data-pressed="true"] .dot {
    --push: 1;
  }

  .text {
    display: grid;
    gap: 2px;
    padding-top: 3px;
    text-align: left;
  }

  .label {
    font-size: var(--fs-md);
  }

  .description {
    font-size: var(--fs-sm);
    color: var(--ink-soft);
  }

  .radio:disabled .label {
    color: var(--ink-faint);
  }
</style>
