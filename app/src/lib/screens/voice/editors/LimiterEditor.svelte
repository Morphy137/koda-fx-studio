<script lang="ts">
  // The limiter: the ceiling nothing may pass and how fast it lets go, the gain-reduction meter
  // and a readout of the output peak against that ceiling.
  import { moduleVisual } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import ParamKnob from "../controls/ParamKnob.svelte";
  import GainReductionLeaf from "../displays/GainReductionLeaf.svelte";
  import PeakReadout from "../displays/PeakReadout.svelte";
  import { controlHue } from "../modules";
  import KnobRow from "./KnobRow.svelte";
  import MeterColumn from "./MeterColumn.svelte";
  import { LIMITER } from "./param-ids";

  const MODULE = "limiter";
  const MAX_REDUCTION_DB = 12;
  const REDUCTION_MARKS_DB = [3, 6, 9];
  const METER_LENGTH = "150px";
  const hue = controlHue(moduleVisual(MODULE).hue);
</script>

<div class="limiter">
  <KnobRow>
    <ParamKnob id={LIMITER.ceiling} size="lg" {hue} />
    <ParamKnob id={LIMITER.release} size="lg" {hue} />
  </KnobRow>
  <MeterColumn caption={t("voice.short.gain_reduction")}>
    <GainReductionLeaf module={MODULE} {hue} maxDb={MAX_REDUCTION_DB} marks={REDUCTION_MARKS_DB} length={METER_LENGTH} />
  </MeterColumn>
  <PeakReadout ceilingId={LIMITER.ceiling} />
</div>

<style>
  .limiter {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--s-5) var(--s-6);
  }
</style>
