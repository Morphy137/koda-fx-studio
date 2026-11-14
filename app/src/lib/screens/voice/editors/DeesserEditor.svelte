<script lang="ts">
  // The de-esser: where the sibilance sits, how far above it triggers and how much it is pulled
  // down, with the gain-reduction meter and a "listen" key to hear just the band. Ratio, attack
  // and release are in Advanced.
  import { moduleVisual } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import ParamKnob from "../controls/ParamKnob.svelte";
  import GainReductionLeaf from "../displays/GainReductionLeaf.svelte";
  import { controlHue } from "../modules";
  import KnobRow from "./KnobRow.svelte";
  import ListenButton from "./ListenButton.svelte";
  import MeterColumn from "./MeterColumn.svelte";
  import { DEESSER } from "./param-ids";

  const MODULE = "deesser";
  const MAX_REDUCTION_DB = 18;
  const REDUCTION_MARKS_DB = [6, 12];
  const METER_LENGTH = "150px";
  const hue = controlHue(moduleVisual(MODULE).hue);
</script>

<div class="deesser">
  <KnobRow>
    <ParamKnob id={DEESSER.frequency} size="lg" {hue} />
    <ParamKnob id={DEESSER.threshold} size="lg" {hue} />
    <ParamKnob id={DEESSER.range} size="lg" {hue} />
  </KnobRow>
  <MeterColumn caption={t("voice.short.gain_reduction")}>
    <GainReductionLeaf module={MODULE} {hue} maxDb={MAX_REDUCTION_DB} marks={REDUCTION_MARKS_DB} length={METER_LENGTH} />
  </MeterColumn>
  <ListenButton />
</div>

<style>
  .deesser {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--s-5) var(--s-6);
  }
</style>
