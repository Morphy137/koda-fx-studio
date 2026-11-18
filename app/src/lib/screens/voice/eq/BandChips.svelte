<script lang="ts">
  // The eight bands as small pills: the coloured dot switches a band on or off (hollow when off),
  // the number selects it.
  import { chain } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { press, tooltip } from "$lib/ui";
  import { bandHue, bandParamId } from "./eq-bands";

  interface Props {
    numbers: number[];
    selected: number;
    onselect: (number: number) => void;
  }

  let { numbers, selected, onselect }: Props = $props();

  function toggle(number: number) {
    const descriptor = chain.descriptor(bandParamId(number, "enabled"));
    if (!descriptor) return;
    chain.setParam(descriptor, chain.values[descriptor.id] === false);
  }
</script>

<ul class="chips" role="list">
  {#each numbers as number (number)}
    {@const on = chain.values[bandParamId(number, "enabled")] !== false}
    <li
      class={["chip slab", number === selected && "selected"]}
      style="--band: var(--{bandHue(number)}); --band-deep: var(--{bandHue(number)}-deep)"
    >
      <button
        type="button"
        class={["dot", on && "on"]}
        role="switch"
        aria-checked={on}
        aria-label={t("audio.eq.band", { n: number })}
        onclick={() => toggle(number)}
        use:press
        use:tooltip={t("audio.eq.band", { n: number })}
      ></button>
      <button
        type="button"
        class="number display-sm"
        aria-pressed={number === selected}
        aria-label={t("audio.eq.band", { n: number })}
        onclick={() => onselect(number)}
      >
        {number}
      </button>
    </li>
  {/each}
</ul>

<style>
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s-2);
    margin: 0;
    padding: 0 0 var(--lift-1);
    list-style: none;
  }

  .chip {
    --lift: var(--lift-1);
    --shade: var(--shadow-color);
    display: inline-flex;
    align-items: center;
    gap: var(--s-1);
    padding: var(--s-1) var(--s-3) var(--s-1) var(--s-2);
    border-radius: var(--r-pill);
    background: var(--surface-2);
    color: var(--ink);
  }

  .chip.selected {
    --shade: var(--band-deep);
    background: var(--band);
    color: var(--ink);
  }

  .dot {
    position: relative;
    width: 20px;
    height: 20px;
    border-radius: 50%;
    background: transparent;
    box-shadow: inset 0 0 0 3px var(--band);
    transition:
      background-color var(--dur-2) var(--ease-out),
      box-shadow var(--dur-2) var(--ease-out),
      transform var(--dur-2) var(--ease-spring);
  }

  .dot.on {
    background: var(--band);
    box-shadow: inset 0 0 0 3px var(--band), 0 var(--lift-1) 0 var(--band-deep);
  }

  .selected .dot {
    box-shadow: inset 0 0 0 3px var(--thumb);
  }

  .selected .dot.on {
    background: var(--thumb);
    box-shadow: inset 0 0 0 3px var(--thumb);
  }

  .dot:global([data-pressed="true"]) {
    transform: scale(0.85);
  }

  .number {
    min-width: 1.4ch;
    padding: 0;
    border-radius: var(--r-xs);
    line-height: 1;
    text-box: trim-both cap alphabetic;
  }
</style>
