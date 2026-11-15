<script lang="ts">
  // A thin bar under a chain tile that fills from the left as the module reduces more gain. It
  // reads one meter and moves with a transform, so it costs nothing per frame beyond one style.
  import { engine, type GainReductionModule } from "$lib/audio";

  interface Props {
    module: GainReductionModule;
  }

  /** Gain reduction that fills the bar completely, in dB. */
  const FULL_SCALE_DB = 18;

  let { module }: Props = $props();

  const fill = $derived(Math.min(1, Math.max(0, (engine.meters?.[module].gain_reduction_db ?? 0) / FULL_SCALE_DB)));
</script>

<span class="tick" aria-hidden="true"><span class="fill" style:transform="scaleX({fill})"></span></span>

<style>
  .tick {
    display: block;
    height: 4px;
    overflow: hidden;
    border-radius: var(--r-pill);
    background: color-mix(in srgb, currentColor 18%, transparent);
  }

  .fill {
    display: block;
    height: 100%;
    border-radius: inherit;
    background: currentColor;
    transform-origin: left center;
  }
</style>
