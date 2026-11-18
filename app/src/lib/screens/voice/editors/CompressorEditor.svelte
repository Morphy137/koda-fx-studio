<script lang="ts">
  // The compressor: the transfer curve with a live dot, the threshold, ratio and make-up knobs
  // and the gain-reduction meter. Attack, release, knee, mix and auto make-up are in Advanced.
  import { moduleVisual } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import ParamKnob from "../controls/ParamKnob.svelte";
  import GainReductionLeaf from "../displays/GainReductionLeaf.svelte";
  import TransferCurve from "../displays/TransferCurve.svelte";
  import { controlHue } from "../modules";
  import KnobRow from "./KnobRow.svelte";
  import MeterColumn from "./MeterColumn.svelte";
  import { COMPRESSOR } from "./param-ids";

  const MODULE = "compressor";
  const MAX_REDUCTION_DB = 24;
  const METER_LENGTH = "190px";
  const hue = controlHue(moduleVisual(MODULE).hue);
</script>

<div class="compressor">
  <div class="curve"><TransferCurve /></div>
  <KnobRow>
    <ParamKnob id={COMPRESSOR.threshold} size="lg" {hue} />
    <ParamKnob id={COMPRESSOR.ratio} size="lg" {hue} />
    <ParamKnob id={COMPRESSOR.makeup} size="lg" {hue} />
  </KnobRow>
  <MeterColumn caption={t("voice.short.gain_reduction")}>
    <GainReductionLeaf module={MODULE} {hue} maxDb={MAX_REDUCTION_DB} length={METER_LENGTH} />
  </MeterColumn>
</div>

<style>
  .compressor {
    display: grid;
    grid-template-columns: minmax(190px, 250px) minmax(0, 1fr) auto;
    align-items: center;
    gap: var(--s-5);
  }

  @media (max-width: 820px) {
    .compressor {
      grid-template-columns: minmax(0, 1fr) auto;
    }

    .curve {
      grid-column: 1 / -1;
    }
  }
</style>
