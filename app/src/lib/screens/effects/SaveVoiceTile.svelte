<script lang="ts">
  // The "save current voice" tile that ends the grid: a quiet block with a plus, as tall as a card.
  import type { HTMLButtonAttributes } from "svelte/elements";
  import { Icon, press } from "$lib/ui";

  interface Props extends Omit<HTMLButtonAttributes, "children"> {
    label: string;
  }

  const ICON_SIZE = 20;

  let { label, class: className, ...rest }: Props = $props();
</script>

<button type="button" class={["tile slab", className]} use:press {...rest}>
  <span class="plus"><Icon name="plus" size={ICON_SIZE} /></span>
  <span class="label display">{label}</span>
</button>

<style>
  .tile {
    --shade: var(--shadow-color);
    display: flex;
    align-items: center;
    gap: var(--s-3);
    width: 100%;
    min-height: 64px;
    padding: var(--s-2) var(--s-3);
    border-radius: var(--r-lg);
    background: var(--surface);
    color: var(--ink-soft);
    text-align: left;
  }

  .plus {
    display: grid;
    flex: none;
    place-items: center;
    width: 40px;
    height: 40px;
    border-radius: var(--r-pill);
    background: var(--surface-2);
    color: var(--ink);
    transition:
      transform var(--dur-3) var(--ease-spring),
      background-color var(--dur-2) var(--ease-out),
      color var(--dur-2) var(--ease-out);
  }

  .tile:hover .plus,
  .tile:focus-visible .plus {
    transform: rotate(90deg) scale(1.08);
    background: var(--accent);
    color: var(--on-accent);
  }

  .label {
    flex: 1;
    min-width: 0;
    padding-top: 0.2em;
    font-size: var(--fs-md);
    line-height: 1.15;
    overflow-wrap: anywhere;
  }
</style>
