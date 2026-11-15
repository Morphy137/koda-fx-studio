<script lang="ts">
  // The gain-reduction meter of one dynamics module, reading its own meter so only this leaf
  // follows the 30 Hz stream.
  import { engine, type GainReductionModule } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { GainReductionMeter, type Hue } from "$lib/ui/audio";

  interface Props {
    module: GainReductionModule;
    hue: Hue;
    /** Reduction that fills the whole meter, in dB. */
    maxDb?: number;
    marks?: number[];
    length?: string;
  }

  const DEFAULT_MAX_DB = 24;
  const DEFAULT_LENGTH = "150px";

  let { module, hue, maxDb = DEFAULT_MAX_DB, marks, length = DEFAULT_LENGTH }: Props = $props();
</script>

<GainReductionMeter
  style="--length: {length}"
  showValue
  {hue}
  {maxDb}
  {marks}
  reductionDb={engine.meters?.[module].gain_reduction_db ?? 0}
  format={(db) => t("audio.unit.db", { value: db.toFixed(1) })}
  ariaLabel={t("audio.meter.gain_reduction")}
/>
