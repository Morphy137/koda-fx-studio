<script lang="ts">
  // Input and output gain: one large bipolar knob, the level meter beside it and a live waveform
  // of the signal at that point. The output editor adds the loudness bar against the reference.
  import { moduleVisual } from "$lib/audio";
  import { LiveWaveform } from "$lib/audio/live";
  import { t } from "$lib/i18n/index.svelte";
  import ParamKnob from "../controls/ParamKnob.svelte";
  import Display from "../displays/Display.svelte";
  import LevelLeaf from "../displays/LevelLeaf.svelte";
  import LoudnessLeaf from "../displays/LoudnessLeaf.svelte";
  import { controlHue, OUTPUT_MODULE } from "../modules";
  import MeterColumn from "./MeterColumn.svelte";
  import { GAIN } from "./param-ids";

  interface Props {
    moduleId: string;
  }

  /** Speech peaks sit well below full scale, so the lane magnifies them. */
  const LANE_GAIN = 4;
  const LANE_HEIGHT = "150px";

  let { moduleId }: Props = $props();

  const output = $derived(moduleId === OUTPUT_MODULE);
  const hue = $derived(controlHue(moduleVisual(moduleId).hue));
  const source = $derived(output ? "output" : "input");
</script>

<div class="gain">
  <div class="dial">
    <ParamKnob id={output ? GAIN.output : GAIN.input} size="lg" {hue} />
  </div>
  <MeterColumn caption={output ? t("home.input.out") : t("home.input.in")}>
    <LevelLeaf {source} />
  </MeterColumn>
  <Display class="signal" caption={t("voice.gain.signal")}>
    <LiveWaveform {source} {hue} tone="sunken" gain={LANE_GAIN} style="--height: {LANE_HEIGHT}" />
  </Display>
</div>

{#if output}
  <Display caption={t("audio.loudness.title")}>
    {#snippet aside()}<span class="hint">{t("voice.output.hint")}</span>{/snippet}
    <LoudnessLeaf />
  </Display>
{/if}

<style>
  .gain {
    display: grid;
    grid-template-columns: auto auto minmax(0, 1fr);
    align-items: center;
    gap: var(--s-6);
  }

  .gain :global(.signal) {
    align-self: stretch;
  }

  .hint {
    font-size: var(--fs-sm);
    color: var(--on-sunken-soft);
  }

  @media (max-width: 760px) {
    .gain {
      grid-template-columns: auto minmax(0, 1fr);
    }

    .gain :global(.signal) {
      grid-column: 1 / -1;
    }
  }
</style>
