<script lang="ts">
  import type { HTMLAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import Icon from "../icons/Icon.svelte";
  import { press } from "../motion";
  import { targetIndex } from "./roving";
  import { tooltip } from "./tooltip-state.svelte";

  export interface Swatch {
    /** Value written to `value`; also the hue unless `hue` is given. */
    value: string;
    /** Localised name: accessible name and tooltip. */
    label: string;
    hue?: Hue;
  }

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children" | "onchange"> {
    value?: string;
    options: Swatch[];
    disabled?: boolean;
    onchange?: (value: string) => void;
  }

  const CHECK_SIZE = 20;

  let { value = $bindable(), options, disabled = false, class: className, onchange, ...rest }: Props = $props();

  const buttons: HTMLButtonElement[] = [];
  const items = $derived(options.map(() => ({ disabled })));
  const tabbable = $derived(Math.max(0, options.findIndex((option) => option.value === value)));

  function select(index: number) {
    value = options[index].value;
    onchange?.(value);
  }

  function onkeydown(event: KeyboardEvent, index: number) {
    const target = targetIndex(event, items, index, "both");
    if (target === null || target < 0) return;
    event.preventDefault();
    select(target);
    buttons[target]?.focus();
  }
</script>

<div role="radiogroup" class={["swatches", className]} {...rest}>
  {#each options as option, index (option.value)}
    {@const selected = option.value === value}
    <button
      bind:this={buttons[index]}
      type="button"
      role="radio"
      class={["swatch", "slab", selected && "selected"]}
      style={hueStyle((option.hue ?? option.value) as Hue)}
      aria-checked={selected}
      aria-label={option.label}
      tabindex={index === tabbable ? 0 : -1}
      {disabled}
      onclick={() => select(index)}
      onkeydown={(event) => onkeydown(event, index)}
      use:press
      use:tooltip={{ text: option.label }}
    >
      <span class="check"><Icon name="check" size={CHECK_SIZE} /></span>
    </button>
  {/each}
</div>

<style>
  .swatches {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s-3);
  }

  .swatch {
    display: grid;
    place-items: center;
    width: 40px;
    height: 40px;
    border-radius: var(--r-pill);
    background: var(--c);
    color: var(--on-c);
  }

  .swatch.selected {
    transform: scale(1.12);
  }

  .check {
    display: grid;
    transform: scale(0);
    transition: transform var(--dur-3) var(--ease-spring);
  }

  .selected .check {
    transform: scale(1);
  }
</style>
