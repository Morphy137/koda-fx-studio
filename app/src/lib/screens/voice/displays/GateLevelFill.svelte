<script lang="ts">
  // The live detector level of the gate, filling the track from the left. It lights in the
  // module's colour while the gate is open and greys out while it is closed. The only reader of
  // the gate meter inside the scope; it moves with a transform.
  import { engine } from "$lib/audio";
  import { dbToPercent } from "./gate-scale";

  interface Props {
    minDb: number;
    maxDb: number;
  }

  const FULL = 100;

  let { minDb, maxDb }: Props = $props();

  const level = $derived(dbToPercent(engine.meters?.gate.level_db ?? minDb, minDb, maxDb) / FULL);
  const open = $derived(engine.meters?.gate.open ?? false);
</script>

<span class={["fill", open && "open"]} style:transform="scaleX({level})"></span>

<style>
  .fill {
    position: absolute;
    inset: 0;
    background: var(--on-sunken-soft);
    opacity: 0.55;
    transform-origin: left center;
    transition:
      transform var(--dur-1) linear,
      background-color var(--dur-2) var(--ease-out),
      opacity var(--dur-2) var(--ease-out);
  }

  .open {
    background: var(--c);
    opacity: 1;
  }
</style>
