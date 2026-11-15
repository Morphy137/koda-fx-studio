<script lang="ts">
  // The noise gate: the level display with the draggable threshold, then threshold, range and
  // hold knobs and the "Learn silence" button. Attack, release, ratio and hysteresis are in the
  // Advanced fold.
  import { moduleVisual } from "$lib/audio";
  import ParamKnob from "../controls/ParamKnob.svelte";
  import GateScope from "../displays/GateScope.svelte";
  import { controlHue } from "../modules";
  import GateLearn from "./GateLearn.svelte";
  import KnobRow from "./KnobRow.svelte";
  import { GATE } from "./param-ids";

  const hue = controlHue(moduleVisual("gate").hue);
</script>

<div class="gate">
  <GateScope />
  <div class="controls">
    <KnobRow>
      <ParamKnob id={GATE.threshold} size="lg" {hue} />
      <ParamKnob id={GATE.range} size="lg" {hue} />
      <ParamKnob id={GATE.hold} size="lg" {hue} />
    </KnobRow>
    <GateLearn />
  </div>
</div>

<style>
  .gate {
    display: grid;
    gap: var(--s-5);
  }

  .controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--s-5) var(--s-6);
  }
</style>
