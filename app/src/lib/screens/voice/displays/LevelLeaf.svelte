<script lang="ts">
  // A level meter of the microphone input or the chain output. The only reader of the 30 Hz
  // levels: the numbers go straight into the canvas, nothing around it re-renders.
  import { engine } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { LevelMeter } from "$lib/ui/audio";

  interface Props {
    source: "input" | "output";
    /** Meter length as a CSS length. */
    length?: string;
  }

  const DEFAULT_LENGTH = "176px";

  let { source, length = DEFAULT_LENGTH }: Props = $props();

  let clipped = $state(false);
</script>

<LevelMeter
  style="--length: {length}"
  scale
  rmsDb={source === "input" ? engine.inputRmsDb : engine.outputRmsDb}
  peakDb={source === "input" ? engine.inputPeakDb : engine.outputPeakDb}
  bind:clipped
  clipLabel={t("home.input.reset_clip")}
  aria-label={source === "input" ? t("home.input.in") : t("home.input.out")}
/>
