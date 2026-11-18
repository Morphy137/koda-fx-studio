<script lang="ts">
  // The denoiser's voice-activity probability as a ring with the percentage in its middle.
  import { engine } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { DonutRing } from "$lib/ui/audio";

  const PERCENT = 100;
  const RING_SIZE = "132px";
  const RING_THICKNESS = 14;

  const percent = $derived(Math.round((engine.meters?.denoise.voice_probability ?? 0) * PERCENT));
</script>

<DonutRing
  value={percent}
  min={0}
  max={PERCENT}
  hue="green"
  size={RING_SIZE}
  thickness={RING_THICKNESS}
  ariaLabel={t("audio.meter.voice")}
  valueText={t("audio.unit.percent", { value: percent })}
>
  <span class="mono value">{percent}</span>
</DonutRing>

<style>
  .value {
    display: inline-block;
    inline-size: 3ch;
    font-size: var(--fs-2xl);
    font-variant-numeric: tabular-nums;
    color: var(--on-sunken);
    text-align: center;
    white-space: nowrap;
  }
</style>
