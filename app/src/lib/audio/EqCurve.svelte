<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import type { ChainStore } from "./chain.svelte";
  import {
    EQ_GRID_DB,
    EQ_GRID_HZ,
    EQ_RANGE_DB,
    EQ_VIEW_HEIGHT,
    EQ_VIEW_WIDTH,
    buildCurvePath,
    curveFrequencies,
    decibelsToY,
    formatGridFrequency,
    frequencyToX,
  } from "./eq-curve";

  interface Props {
    chain: ChainStore;
    /** True when the equaliser module is switched off: the curve is drawn dimmed. */
    dimmed: boolean;
  }

  let { chain, dimmed }: Props = $props();

  const frequencies = curveFrequencies();
  let path = $state("");
  let latestRequest = 0;

  $effect(() => {
    // Redraw whenever the backend's equaliser settings may have changed.
    void chain.eqRevision;
    const request = ++latestRequest;
    void chain.eqResponse(frequencies).then((response) => {
      if (request !== latestRequest) return;
      path = buildCurvePath(frequencies, response);
    });
  });
</script>

<svg
  class="eq-curve"
  class:dimmed
  viewBox="0 0 {EQ_VIEW_WIDTH} {EQ_VIEW_HEIGHT}"
  role="img"
  aria-label={dimmed ? t("audio.eq.curve_off") : t("audio.eq.curve_label")}
>
  {#each EQ_GRID_DB as decibels (decibels)}
    <line class:zero={decibels === 0} x1="0" x2={EQ_VIEW_WIDTH} y1={decibelsToY(decibels)} y2={decibelsToY(decibels)} />
  {/each}
  {#each EQ_GRID_HZ as hertz (hertz)}
    <line x1={frequencyToX(hertz)} x2={frequencyToX(hertz)} y1="0" y2={EQ_VIEW_HEIGHT} />
    <text x={frequencyToX(hertz) + 2} y={EQ_VIEW_HEIGHT - 3}>{formatGridFrequency(hertz)}</text>
  {/each}
  <text class="range" x="3" y="10">{t("audio.unit.db", { value: `+${EQ_RANGE_DB}` })}</text>
  <text class="range" x="3" y={EQ_VIEW_HEIGHT - 3}>{t("audio.unit.db", { value: `-${EQ_RANGE_DB}` })}</text>
  <path d={path} />
</svg>

<style>
  .eq-curve {
    width: 100%;
    max-width: 36rem;
    height: auto;
    background: #0b0c10;
    border: 1px solid #2a2d38;
    border-radius: 6px;
  }

  line {
    stroke: #232632;
    stroke-width: 1;
  }

  line.zero {
    stroke: #3a3f50;
  }

  text {
    fill: var(--muted);
    font-size: 8px;
  }

  path {
    fill: none;
    stroke: var(--accent);
    stroke-width: 2;
    stroke-linejoin: round;
  }

  .dimmed path {
    stroke: var(--muted);
    stroke-dasharray: 4 3;
  }
</style>
