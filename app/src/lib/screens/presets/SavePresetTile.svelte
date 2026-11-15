<script lang="ts">
  // The "save current as…" tile that sits after the presets: a quiet block with a plus.
  import type { HTMLButtonAttributes } from "svelte/elements";
  import { Icon, press } from "$lib/ui";

  interface Props extends Omit<HTMLButtonAttributes, "children"> {
    label: string;
  }

  const ICON_SIZE = 30;

  let { label, class: className, ...rest }: Props = $props();
</script>

<button type="button" class={["tile slab", className]} use:press {...rest}>
  <span class="plus"><Icon name="plus" size={ICON_SIZE} /></span>
  <span class="label display-sm">{label}</span>
</button>

<style>
  .tile {
    --shade: var(--shadow-color);
    display: grid;
    align-content: center;
    justify-items: center;
    gap: var(--s-2);
    width: 100%;
    height: var(--tile-height, 132px);
    padding: var(--s-3);
    border-radius: var(--r-xl);
    background: var(--surface);
    color: var(--ink-soft);
    text-align: center;
  }

  .plus {
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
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
    transform: rotate(90deg) scale(1.1);
    background: var(--accent);
    color: var(--on-accent);
  }

  .label {
    font-size: var(--fs-sm);
    letter-spacing: 0.06em;
  }
</style>
