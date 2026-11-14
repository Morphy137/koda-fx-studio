<script lang="ts">
  // A small marker at the noise floor the gate learned last, when there is one.
  import { engine } from "$lib/audio";
  import { dbToPercent } from "./gate-scale";

  interface Props {
    minDb: number;
    maxDb: number;
  }

  let { minDb, maxDb }: Props = $props();

  const floor = $derived(engine.meters?.gate.learned_floor_db ?? null);
</script>

{#if floor !== null}
  <span class="floor" style:left="{dbToPercent(floor, minDb, maxDb)}%" aria-hidden="true"></span>
{/if}

<style>
  .floor {
    position: absolute;
    bottom: 0;
    width: 12px;
    height: 7px;
    margin-left: -6px;
    background: var(--on-sunken);
    clip-path: polygon(50% 0, 100% 100%, 0 100%);
    transition: left var(--dur-4) var(--ease-out);
  }
</style>
