<script lang="ts">
  // The compressor's transfer curve: input level across, output level up, with the 1:1 line, the
  // threshold, the knee and the make-up lift drawn from the current settings, and a live dot that
  // rides the curve at the current level. The curve path animates when a setting changes.
  import { chain, numericValue } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import Display from "./Display.svelte";
  import { compressorOutputDb, samplePath } from "./curves";
  import TransferDot from "./TransferDot.svelte";

  const MODULE = "compressor";
  const CURVE_STEPS = 60;
  const GRID_STEP_DB = 12;
  const FULL = 100;

  const range = $derived(chain.descriptor(`${MODULE}.threshold_db`));
  const minDb = $derived(range?.min ?? 0);
  const maxDb = $derived(range?.max ?? 0);
  const threshold = $derived(numericValue(chain.values[`${MODULE}.threshold_db`], 0));
  const ratio = $derived(numericValue(chain.values[`${MODULE}.ratio`], 1));
  const knee = $derived(numericValue(chain.values[`${MODULE}.knee_db`], 0));
  const manualMakeup = $derived(numericValue(chain.values[`${MODULE}.makeup_db`], 0));
  const makeup = $derived(chain.values[`${MODULE}.auto_makeup`] === true ? 0 : manualMakeup);

  const span = $derived(Math.max(maxDb - minDb, 1));
  const toX = (db: number) => Math.min(1, Math.max(0, (db - minDb) / span)) * FULL;
  const toY = (db: number) => FULL - toX(db);

  const curve = $derived(
    samplePath(
      (input) => compressorOutputDb(input, threshold, ratio, knee) + makeup,
      minDb,
      maxDb,
      CURVE_STEPS,
      (input, output) => [toX(input), toY(output)],
    ),
  );
  const unity = $derived(`M${toX(minDb)} ${toY(minDb)}L${toX(maxDb)} ${toY(maxDb)}`);
  const grid = $derived.by(() => {
    const lines: number[] = [];
    for (let db = Math.ceil(minDb / GRID_STEP_DB) * GRID_STEP_DB; db <= maxDb; db += GRID_STEP_DB) lines.push(db);
    return lines;
  });
</script>

<Display caption={t("voice.compressor.curve")}>
  <div class="plot">
    <svg viewBox="0 0 {FULL} {FULL}" preserveAspectRatio="none" aria-hidden="true">
      {#each grid as db (db)}
        <line class="grid" x1={toX(db)} y1="0" x2={toX(db)} y2={FULL} />
        <line class="grid" x1="0" y1={toY(db)} x2={FULL} y2={toY(db)} />
      {/each}
      <path class="unity" d={unity} />
      <line class="threshold" x1={toX(threshold)} y1="0" x2={toX(threshold)} y2={FULL} />
      <line class="threshold" x1="0" y1={toY(threshold)} x2={FULL} y2={toY(threshold)} />
      <path class="curve" d={curve} style:d={`path("${curve}")`} />
    </svg>
    <TransferDot {minDb} {maxDb} makeupDb={makeup} />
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

  .grid {
    stroke: var(--on-sunken-soft);
    stroke-width: 1;
    opacity: 0.18;
  }

  .unity {
    stroke: var(--on-sunken-soft);
    stroke-width: 1.5;
    stroke-dasharray: 4 5;
    opacity: 0.6;
  }

  .threshold {
    stroke: var(--c);
    stroke-width: 1.5;
    stroke-dasharray: 2 4;
    opacity: 0.8;
  }

  .curve {
    stroke: var(--c);
    stroke-width: 3.5;
    stroke-linecap: round;
    stroke-linejoin: round;
    transition: d var(--dur-2) var(--ease-out);
  }
</style>
