<script lang="ts">
  // The live point riding the compressor's transfer curve: input level across, the level after
  // gain reduction up. The only reader of the meters in the curve display.
  import { engine } from "$lib/audio";

  interface Props {
    minDb: number;
    maxDb: number;
    /** Fixed gain added after the compressor, in dB. */
    makeupDb: number;
  }

  const FULL = 100;

  let { minDb, maxDb, makeupDb }: Props = $props();

  const span = $derived(Math.max(maxDb - minDb, 1));
  const inputDb = $derived(engine.inputRmsDb);
  const reductionDb = $derived(engine.meters?.compressor.gain_reduction_db ?? 0);
  const x = $derived(Math.min(1, Math.max(0, (inputDb - minDb) / span)) * FULL);
  const y = $derived(Math.min(1, Math.max(0, (inputDb - reductionDb + makeupDb - minDb) / span)) * FULL);
  const visible = $derived(engine.running && inputDb > minDb);
</script>

<span class={["dot", visible && "live"]} style:left="{x}%" style:top="{FULL - y}%" aria-hidden="true"></span>

<style>
  .dot {
    position: absolute;
    width: 14px;
    height: 14px;
    margin: -7px 0 0 -7px;
    border-radius: 50%;
    background: var(--thumb);
    box-shadow:
      0 0 0 3px var(--c),
      0 var(--lift-1) 0 3px var(--c-deep);
    opacity: 0;
    transition:
      left var(--dur-1) linear,
      top var(--dur-1) linear,
      opacity var(--dur-2) var(--ease-out);
    pointer-events: none;
  }

  .live {
    opacity: 1;
  }
</style>
