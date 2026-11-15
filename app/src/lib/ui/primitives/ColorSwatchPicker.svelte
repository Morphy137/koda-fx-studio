<script lang="ts">
  import type { HTMLAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import Icon from "../icons/Icon.svelte";
  import { press } from "../motion";
  import { onAccentToken } from "../theme.svelte";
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
    /** Adds a last swatch that opens the native colour picker; it is selected when `value` is `custom.value`. */
    custom?: {
      /** Value written to `value` while the custom swatch is selected. */
      value: string;
      /** Current `#rrggbb` colour of the swatch. */
      color: string;
      label: string;
      onpick: (color: string) => void;
    };
  }

  const CHECK_SIZE = 20;

  let { value = $bindable(), options, disabled = false, class: className, onchange, custom, ...rest }: Props = $props();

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
  {#if custom}
    {@const selected = value === custom.value}
    <!-- A colour input is its own control, so it sits beside the radios but looks like one of them. -->
    <label
      class={["swatch", "slab", "custom", selected && "selected"]}
      style="--c: {custom.color}; --c-deep: color-mix(in srgb, {custom.color} 78%, var(--sunken)); --custom-on: {onAccentToken(custom.color)}"
      use:press
      use:tooltip={{ text: custom.label }}
    >
      <input
        type="color"
        class="picker"
        aria-label={custom.label}
        value={custom.color}
        {disabled}
        onclick={() => custom.onpick(custom.color)}
        oninput={(event) => custom.onpick(event.currentTarget.value)}
      />
      <span class="check"><Icon name={selected ? "check" : "plus"} size={CHECK_SIZE} /></span>
    </label>
  {/if}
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

  /* The colour is user-picked, so the glyph is light or dark by the colour's luminance. */
  .custom {
    position: relative;
    cursor: pointer;
    color: var(--custom-on, var(--on-red));
  }

  .custom .check {
    transform: scale(1);
  }

  .picker {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    opacity: 0;
    cursor: pointer;
  }

  .custom:has(.picker:focus-visible) {
    box-shadow:
      var(--focus-ring),
      0 var(--lift) 0 var(--shade);
  }
</style>
