<script lang="ts">
  // The output's current peak in dBFS, turning to a warning when it rides the limiter ceiling.
  import { chain, engine, numericValue, SILENCE_FLOOR_DB } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";

  interface Props {
    /** Parameter id of the ceiling the peak is compared with. */
    ceilingId: string;
  }

  /** A peak this close below the ceiling counts as touching it, in dB. */
  const TOUCH_MARGIN_DB = 0.5;
  const DECIMALS = 1;

  let { ceilingId }: Props = $props();

  const peak = $derived(engine.outputPeakDb);
  const ceiling = $derived(numericValue(chain.values[ceilingId], 0));
  const silent = $derived(peak <= SILENCE_FLOOR_DB);
  const touching = $derived(!silent && peak >= ceiling - TOUCH_MARGIN_DB);
</script>

<div class="peak mono" class:touching aria-label={t("voice.limiter.peak")} role="status">
  <span class="caption">{t("voice.limiter.peak")}</span>
  <span class="number">{silent ? t("audio.loudness.idle") : t("audio.unit.db", { value: peak.toFixed(DECIMALS) })}</span>
</div>

<style>
  .peak {
    display: grid;
    gap: var(--s-1);
    min-width: 120px;
    padding: var(--s-3) var(--s-4);
    border-radius: var(--r-md);
    background: var(--sunken);
    color: var(--on-sunken);
    transition: background-color var(--dur-2) var(--ease-out);
  }

  .caption {
    font-family: var(--font-display);
    font-stretch: var(--display-stretch);
    font-size: var(--fs-xs);
    letter-spacing: var(--display-tracking);
    text-transform: uppercase;
    color: var(--on-sunken-soft);
  }

  .number {
    display: inline-block;
    inline-size: 9ch;
    font-size: var(--fs-xl);
    font-variant-numeric: tabular-nums;
    text-align: right;
    white-space: nowrap;
  }

  .touching {
    background: var(--danger);
    color: var(--on-danger);
  }

  .touching .caption {
    color: inherit;
  }
</style>
