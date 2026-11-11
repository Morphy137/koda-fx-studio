<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import {
    METER_CEILING_DB,
    METER_FLOOR_DB,
    formatDb,
    meterDb,
    meterPercent,
  } from "./format";
  import type { LevelReading } from "./types";

  interface Props {
    label: string;
    level: LevelReading | null;
  }

  let { label, level }: Props = $props();

  const peak = $derived(level?.peak ?? 0);
  const rms = $derived(level?.rms ?? 0);
</script>

<div class="meter-row">
  <span class="meter-label">{label}</span>
  <div
    class="meter"
    role="meter"
    aria-label={label}
    aria-valuemin={METER_FLOOR_DB}
    aria-valuemax={METER_CEILING_DB}
    aria-valuenow={meterDb(peak)}
    aria-valuetext={t("audio.levels.db", { value: formatDb(meterDb(peak)) })}
  >
    <div class="fill peak" style:width="{meterPercent(peak)}%"></div>
    <div class="fill rms" style:width="{meterPercent(rms)}%"></div>
  </div>
  <span class="readout">
    {t("audio.levels.peak")} {t("audio.levels.db", { value: formatDb(meterDb(peak)) })}
    · {t("audio.levels.rms")} {t("audio.levels.db", { value: formatDb(meterDb(rms)) })}
  </span>
</div>

<style>
  .meter-row {
    display: grid;
    grid-template-columns: 6rem 1fr 14rem;
    align-items: center;
    gap: 0.75rem;
  }

  .meter {
    position: relative;
    height: 0.9rem;
    border-radius: 4px;
    background: #0b0c10;
    border: 1px solid #2a2d38;
    overflow: hidden;
  }

  .fill {
    position: absolute;
    inset: 0 auto 0 0;
  }

  .peak {
    background: color-mix(in srgb, var(--accent) 40%, transparent);
  }

  .rms {
    background: var(--accent);
  }

  .readout {
    color: var(--muted);
    font-size: 0.8rem;
    font-variant-numeric: tabular-nums;
  }
</style>
