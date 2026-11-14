<script lang="ts">
  // The total latency of the chain as a small chip; blank while the engine is stopped.
  import { engine, formatMilliseconds } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Chip, tooltip } from "$lib/ui";

  const text = $derived(formatMilliseconds(engine.meters?.latency_ms));
</script>

<span use:tooltip={t("audio.chain.latency")}>
  <Chip hue="neutral" icon="clock">
    <span class="sr-only">{t("audio.chain.latency")}</span>
    <span class="mono value">{text === null ? t("audio.loudness.idle") : t("audio.unit.ms", { value: text })}</span>
  </Chip>
</span>

<style>
  .value {
    display: inline-block;
    inline-size: 8ch;
    font-variant-numeric: tabular-nums;
    text-align: center;
    white-space: nowrap;
  }
</style>
