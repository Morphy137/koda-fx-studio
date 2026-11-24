<script lang="ts">
  // Mic input on Home: the gauge with its sweet spot, input and output level meters and the
  // loudness bar against the -16 LUFS reference. Values come straight from the engine getters and
  // go into canvas components, so the 30 Hz stream never re-renders this tree.
  import { engine } from "$lib/audio";
  import { MicGauge } from "$lib/audio/live";
  import { t } from "$lib/i18n/index.svelte";
  import { Panel } from "$lib/ui";
  import { LevelMeter, LoudnessBar } from "$lib/ui/audio";

  const TARGET_LUFS = -16;
  const GAUGE_SIZE = 132;

  let inputClipped = $state(false);
  let outputClipped = $state(false);
</script>

<Panel padding="md" class="input-panel" data-tour="input-meter" aria-label={t("home.input.title")}>
  <h2 class="display section">{t("home.input.title")}</h2>
  <div class="dials">
    <MicGauge size={GAUGE_SIZE} />
    <div class="meters">
      <div class="meter">
        <span class="display-sm caption">{t("home.input.in")}</span>
        <LevelMeter
          orientation="horizontal"
          style="--length: 100%"
          rmsDb={engine.inputRmsDb}
          peakDb={engine.inputPeakDb}
          bind:clipped={inputClipped}
          clipLabel={t("home.input.reset_clip")}
          aria-label={t("home.input.in")}
        />
      </div>
      <div class="meter">
        <span class="display-sm caption">{t("home.input.out")}</span>
        <LevelMeter
          orientation="horizontal"
          style="--length: 100%"
          rmsDb={engine.outputRmsDb}
          peakDb={engine.outputPeakDb}
          bind:clipped={outputClipped}
          clipLabel={t("home.input.reset_clip")}
          aria-label={t("home.input.out")}
        />
      </div>
      <div class="loudness">
        <LoudnessBar
          style="--length: 100%"
          shortTermLufs={engine.shortTermLufs}
          momentaryLufs={engine.momentaryLufs}
          target={TARGET_LUFS}
          shortLabel={t("audio.loudness.short_term")}
          momentaryLabel={t("audio.loudness.momentary")}
          ariaLabel={t("audio.loudness.title")}
        />
      </div>
    </div>
  </div>
</Panel>

<style>
  :global(.input-panel) {
    height: 100%;
  }

  .section {
    margin-bottom: var(--s-2);
  }

  .dials {
    display: flex;
    align-items: center;
    gap: var(--s-5);
  }

  .meters {
    display: grid;
    flex: 1;
    gap: var(--s-3);
    min-width: 0;
  }

  .meter {
    display: grid;
    grid-template-columns: 2.4em minmax(0, 1fr);
    align-items: center;
    gap: var(--s-2);
  }

  .caption {
    color: var(--ink-soft);
  }

  .loudness {
    margin-top: var(--s-1);
  }
</style>
