<script lang="ts">
  // A grid of icons to choose one from, as a radio group with roving focus. The chosen icon is drawn
  // as a flat block in `hue`, so the picker previews how the icon looks on the card.
  import type { HTMLAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import Icon from "../icons/Icon.svelte";
  import type { IconName } from "../icons/shapes";
  import { press } from "../motion";
  import { targetIndex } from "./roving";
  import { tooltip } from "./tooltip-state.svelte";

  export interface IconChoice {
    value: IconName;
    /** Localised name: accessible name and tooltip. */
    label: string;
  }

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children" | "onchange"> {
    value?: IconName;
    options: IconChoice[];
    hue?: Hue;
    onchange?: (value: IconName) => void;
  }

  const ICON_SIZE = 22;

  let { value = $bindable(), options, hue = "accent", class: className, style, onchange, ...rest }: Props = $props();

  const buttons: HTMLButtonElement[] = [];
  const items = $derived(options.map(() => ({ disabled: false })));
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

<div role="radiogroup" class={["icons", className]} style="{hueStyle(hue)}{style ?? ''}" {...rest}>
  {#each options as option, index (option.value)}
    {@const selected = option.value === value}
    <button
      bind:this={buttons[index]}
      type="button"
      role="radio"
      class={["choice", selected && "selected slab"]}
      aria-checked={selected}
      aria-label={option.label}
      tabindex={index === tabbable ? 0 : -1}
      onclick={() => select(index)}
      onkeydown={(event) => onkeydown(event, index)}
      use:press
      use:tooltip={{ text: option.label }}
    >
      <Icon name={option.value} size={ICON_SIZE} />
    </button>
  {/each}
</div>

<style>
  .icons {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s-2);
  }

  .choice {
    display: grid;
    place-items: center;
    width: var(--ctl-md);
    height: var(--ctl-md);
    border-radius: var(--r-md);
    background: color-mix(in srgb, var(--ink) 8%, transparent);
    color: var(--ink);
    transition:
      background-color var(--dur-2) var(--ease-out),
      color var(--dur-2) var(--ease-out);
  }

  .choice:hover {
    background: color-mix(in srgb, var(--ink) 16%, transparent);
  }

  .choice:focus-visible {
    box-shadow: var(--focus-ring);
  }

  .choice.selected {
    background: var(--c);
    color: var(--on-c);
  }
</style>
