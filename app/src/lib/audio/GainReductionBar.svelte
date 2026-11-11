<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";

  interface Props {
    label: string;
    /** Gain reduction in positive dB; 0 means idle. */
    reductionDb: number;
  }

  let { label, reductionDb }: Props = $props();

  /** Reduction at which the bar is full. */
  const SCALE_DB = 24;
  const PERCENT = 100;
  const DECIMALS = 1;

  const clamped = $derived(Math.min(SCALE_DB, Math.max(0, Number.isFinite(reductionDb) ? reductionDb : 0)));
  const readout = $derived(t("audio.unit.db", { value: clamped.toFixed(DECIMALS) }));
</script>

<div class="row">
  <span class="label">{label}</span>
  <div
    class="bar"
    role="meter"
    aria-label={label}
    aria-valuemin={0}
    aria-valuemax={SCALE_DB}
    aria-valuenow={clamped}
    aria-valuetext={readout}
  >
    <div class="fill" style:width="{(clamped / SCALE_DB) * PERCENT}%"></div>
  </div>
  <span class="readout">{readout}</span>
</div>

<style>
  .row {
    display: grid;
    grid-template-columns: 7rem 1fr 4.5rem;
    align-items: center;
    gap: 0.5rem;
  }

  .label,
  .readout {
    color: var(--muted);
    font-size: 0.8rem;
  }

  .readout {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }

  .bar {
    height: 0.6rem;
    border-radius: 4px;
    background: #0b0c10;
    border: 1px solid #2a2d38;
    overflow: hidden;
    position: relative;
  }

  .fill {
    position: absolute;
    inset: 0 0 0 auto;
    background: var(--warning);
  }
</style>
