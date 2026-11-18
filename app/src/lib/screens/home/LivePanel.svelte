<script lang="ts">
  // The live lanes of Home: the microphone and the processed output as two scrolling waveform
  // "tracks" in their own hues, and the spectrum with the input drawn behind the output.
  import { LiveSpectrum, LiveWaveform } from "$lib/audio/live";
  import { t } from "$lib/i18n/index.svelte";
  import { Panel } from "$lib/ui";

  const LANE_HEIGHT = "64px";
  /** Speech peaks sit well below full scale, so the lanes amplify what they draw. */
  const LANE_GAIN = 4;
  const SPECTRUM_HEIGHT = "152px";
</script>

<div class="live">
  <Panel padding="lg" class="lanes" aria-label={t("home.live.lanes")}>
    <h2 class="display section">{t("home.live.title")}</h2>
    <div class="track">
      <span class="name display purple">{t("home.lane.input")}</span>
      <LiveWaveform source="input" hue="purple" gain={LANE_GAIN} style="--height: {LANE_HEIGHT}" />
    </div>
    <div class="track">
      <span class="name display green">{t("home.lane.output")}</span>
      <LiveWaveform source="output" hue="green" gain={LANE_GAIN} style="--height: {LANE_HEIGHT}" />
    </div>
  </Panel>

  <Panel padding="lg" class="spectrum" aria-label={t("home.live.spectrum")}>
    <header class="head">
      <h2 class="display section">{t("home.live.spectrum")}</h2>
      <span class="legend display-sm">
        <span class="swatch out" aria-hidden="true"></span>{t("home.lane.output")}
        <span class="swatch in" aria-hidden="true"></span>{t("home.lane.input")}
      </span>
    </header>
    <LiveSpectrum hue="accent" compareHue="blue" style="--height: {SPECTRUM_HEIGHT}" />
  </Panel>
</div>

<style>
  .live {
    display: grid;
    grid-template-columns: minmax(0, 7fr) minmax(0, 5fr);
    gap: var(--s-4);
  }

  .section {
    margin-bottom: var(--s-3);
  }

  .head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--s-3);
  }

  .legend {
    display: inline-flex;
    align-items: center;
    gap: var(--s-2);
    color: var(--ink-soft);
  }

  .swatch {
    width: 10px;
    height: 10px;
    margin-left: var(--s-2);
    border-radius: var(--r-pill);
  }

  .swatch.out {
    background: var(--accent);
  }

  .swatch.in {
    background: var(--blue);
  }

  .track {
    display: grid;
    grid-template-columns: 52px minmax(0, 1fr);
    align-items: center;
    gap: var(--s-3);
  }

  .track + .track {
    margin-top: var(--s-3);
  }

  .name {
    font-size: var(--fs-lg);
  }

  .purple {
    color: var(--purple);
  }

  .green {
    color: var(--green-deep);
  }

  @media (max-width: 860px) {
    .live {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
