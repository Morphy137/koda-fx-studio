<script lang="ts">
  // The saturation stage's waveshaper: how a sample from -1 to 1 comes out for the current drive,
  // character and mix, against the straight dry line. The curve path animates on every change.
  import { chain, numericValue } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import Display from "./Display.svelte";
  import { samplePath, shaperOutput } from "./curves";

  const MODULE = "saturation";
  const CURVE_STEPS = 64;
  const FULL = 100;
  /** The plot shows slightly more than full scale on each side so a clipped peak stays visible. */
  const VIEW_LIMIT = 1.15;
  const ASYMMETRIC = "asymmetric";

  const drive = $derived(numericValue(chain.values[`${MODULE}.drive_db`], 0));
  const mix = $derived(numericValue(chain.values[`${MODULE}.mix`], 1));
  const asymmetric = $derived(chain.values[`${MODULE}.character`] === ASYMMETRIC);

  const toX = (sample: number) => ((sample + VIEW_LIMIT) / (2 * VIEW_LIMIT)) * FULL;
  const toY = (sample: number) => FULL - toX(sample);

  const curve = $derived(
    samplePath((sample) => shaperOutput(sample, drive, asymmetric, mix), -1, 1, CURVE_STEPS, (sample, output) => [
      toX(sample),
      toY(Math.max(-VIEW_LIMIT, Math.min(VIEW_LIMIT, output))),
    ]),
  );
  const dry = `M${toX(-1)} ${toY(-1)}L${toX(1)} ${toY(1)}`;
</script>

<Display caption={t("voice.saturation.curve")}>
  <div class="plot">
    <svg viewBox="0 0 {FULL} {FULL}" preserveAspectRatio="none" aria-hidden="true">
      <line class="axis" x1={FULL / 2} y1="0" x2={FULL / 2} y2={FULL} />
      <line class="axis" x1="0" y1={FULL / 2} x2={FULL} y2={FULL / 2} />
      <path class="dry" d={dry} />
      <path class="curve" d={curve} style:d={`path("${curve}")`} />
    </svg>
  </div>
</Display>

<style>
  .plot {
    position: relative;
    width: min(100%, 230px);
    aspect-ratio: 1;
    margin-inline: auto;
    border-radius: var(--r-sm);
    background: var(--sunken-2);
    overflow: hidden;
  }

  svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
  }

  line,
  path {
    fill: none;
    vector-effect: non-scaling-stroke;
  }

  .axis {
    stroke: var(--on-sunken-soft);
    stroke-width: 1;
    opacity: 0.25;
  }

  .dry {
    stroke: var(--on-sunken-soft);
    stroke-width: 1.5;
    stroke-dasharray: 4 5;
    opacity: 0.6;
  }

  .curve {
    stroke: var(--c);
    stroke-width: 3.5;
    stroke-linecap: round;
    stroke-linejoin: round;
    transition: d var(--dur-2) var(--ease-out);
  }
</style>
