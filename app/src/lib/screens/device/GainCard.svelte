<script lang="ts">
  // Input gain: a large knob beside the live gauge, so the gain can be set by watching the needle
  // reach the green zone.
  import { chain, micHardware } from "$lib/audio";
  import { MicGauge } from "$lib/audio/live";
  import { t } from "$lib/i18n/index.svelte";
  import { Divider, Icon, Panel, Slider, Toggle } from "$lib/ui";
  import { Knob } from "$lib/ui/audio";

  const MIN_DB = -24;
  const MAX_DB = 24;
  const STEP_DB = 0.5;
  const HINT_ICON_SIZE = 18;

  const format = (db: number) => `${db > 0 ? "+" : ""}${db.toFixed(1)}`;
  const formatLevel = (db: number) => t("audio.levels.db", { value: db.toFixed(1) });

  const level = $derived(micHardware.level);
  const status = $derived(micHardware.status);
  const statusText = $derived(
    status === "unsupported" ? t("device.hw_level.unsupported") : status === "error" ? t("device.hw_level.error") : t("device.hw_level.no_device"),
  );
</script>

<Panel padding="lg" aria-label={t("device.gain.title")}>
  <h3 class="display title">{t("device.gain.title")}</h3>
  <p class="caption">{t("device.hw_level.software")}</p>
  <div class="row">
    <Knob
      size="lg"
      wheel={false}
      hue="accent"
      min={MIN_DB}
      max={MAX_DB}
      step={STEP_DB}
      bipolar
      origin={0}
      defaultValue={0}
      value={chain.inputGainDb}
      ariaLabel={t("device.gain.title")}
      editLabel={t("common.type_value")}
      {format}
      oninput={(db) => chain.setInputGainDb(db)}
    />
    <MicGauge size={220} />
  </div>
  <p class="hint"><Icon name="info" size={HINT_ICON_SIZE} />{t("device.gain.hint")}</p>

<Divider class="split" />

<section class="hw" aria-label={t("device.hw_level.title")}>
  <h3 class="display title">{t("device.hw_level.title")}</h3>
  {#if level}
    <div class="hw-row">
      <div class="slider">
        <Slider
          bubble="always"
          min={level.min_db}
          max={level.max_db}
          step={micHardware.uiStep}
          value={level.db}
          format={formatLevel}
          aria-label={t("device.hw_level.level")}
          oninput={(db) => micHardware.setLevelDb(db)}
        />
        <p class="range">{t("device.hw_level.range", { min: level.min_db.toFixed(1), max: level.max_db.toFixed(1) })}</p>
      </div>
      <Toggle checked={level.muted} hue="warn" label={t("device.hw_level.mute")} onchange={(muted) => micHardware.setMuted(muted)} />
    </div>
    <p class="hint"><Icon name="info" size={HINT_ICON_SIZE} />{t("device.hw_level.hint")}</p>
  {:else}
    <p class="hint"><Icon name="info" size={HINT_ICON_SIZE} />{statusText}</p>
  {/if}
</section>
</Panel>

<style>
  .title {
    margin-bottom: var(--s-3);
  }

  .row {
    display: flex;
    align-items: center;
    justify-content: space-around;
    gap: var(--s-5);
    flex-wrap: wrap;
  }

  .caption {
    margin-bottom: var(--s-2);
    color: var(--ink-soft);
    font-size: var(--fs-sm);
  }

  :global(.split) {
    margin-block: var(--s-4);
  }

  .hw-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--s-5);
    flex-wrap: wrap;
  }

  .slider {
    flex: 1 1 14rem;
    min-width: 0;
    padding-top: var(--s-5);
  }

  .range {
    margin-top: var(--s-2);
    color: var(--ink-soft);
    font-size: var(--fs-sm);
  }

  .hint {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    margin-top: var(--s-3);
    color: var(--ink-soft);
    font-size: var(--fs-sm);
  }
</style>
