<script lang="ts">
  // The tiny live indicator under a chain tile: gain reduction for the dynamics modules, voice
  // activity for the denoiser, echo removed for the echo canceller, a level bar for the gain stages. It is the only part of a tile
  // that reads the 30 Hz meters, and it moves with a transform so a frame costs one style write.
  import { engine, GAIN_REDUCTION_MODULES, type GainReductionModule } from "$lib/audio";
  import { ECHO_MODULE, INPUT_MODULE, OUTPUT_MODULE } from "../modules";

  interface Props {
    moduleId: string;
    enabled: boolean;
  }

  /** Gain reduction that fills the bar, in dB. */
  const FULL_SCALE_REDUCTION_DB = 18;
  /** Level at the empty end of the level bar, in dBFS. */
  const LEVEL_FLOOR_DB = -60;
  const DENOISE_MODULE = "denoise";
  /** Echo removed (ERLE) that fills the bar, in dB. */
  const FULL_SCALE_ERLE_DB = 30;

  let { moduleId, enabled }: Props = $props();

  function isReduction(id: string): id is GainReductionModule {
    return (GAIN_REDUCTION_MODULES as readonly string[]).includes(id);
  }

  const hasIndicator = $derived(isReduction(moduleId) || [DENOISE_MODULE, ECHO_MODULE, INPUT_MODULE, OUTPUT_MODULE].includes(moduleId));

  /** Full while the far end plays and AEC3 has no estimate yet; its ERLE once it has one. */
  function echoAmount(): number {
    const meter = engine.meters?.echo_cancel;
    if (meter?.state !== "cancelling") return 0;
    return meter.erle_db === null ? 1 : meter.erle_db / FULL_SCALE_ERLE_DB;
  }

  const fill = $derived.by(() => {
    if (!enabled) return 0;
    let amount = 0;
    if (isReduction(moduleId)) amount = (engine.meters?.[moduleId].gain_reduction_db ?? 0) / FULL_SCALE_REDUCTION_DB;
    else if (moduleId === DENOISE_MODULE) amount = engine.meters?.denoise.voice_probability ?? 0;
    else if (moduleId === ECHO_MODULE) amount = echoAmount();
    else if (moduleId === INPUT_MODULE) amount = 1 - engine.inputRmsDb / LEVEL_FLOOR_DB;
    else if (moduleId === OUTPUT_MODULE) amount = 1 - engine.outputRmsDb / LEVEL_FLOOR_DB;
    return Math.min(1, Math.max(0, amount));
  });
</script>

{#if hasIndicator}
  <span class="bar" aria-hidden="true"><span class="fill" style:transform="scaleX({fill})"></span></span>
{:else}
  <span class="space" aria-hidden="true"></span>
{/if}

<style>
  .bar,
  .space {
    display: block;
    height: 5px;
  }

  .bar {
    overflow: hidden;
    border-radius: var(--r-pill);
    background: color-mix(in srgb, currentColor 20%, transparent);
  }

  .fill {
    display: block;
    height: 100%;
    border-radius: inherit;
    background: currentColor;
    transform-origin: left center;
    transition: transform var(--dur-1) linear;
  }
</style>
