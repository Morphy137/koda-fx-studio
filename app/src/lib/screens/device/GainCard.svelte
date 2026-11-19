<script lang="ts">
  // Input gain, compact: the app gain knob beside a small live gauge (set the gain by watching the
  // needle reach the green zone) and the microphone's own Windows level next to it. Explanations live
  // behind the ⓘ buttons.
  import { chain, micHardware } from "$lib/audio";
  import { MicGauge } from "$lib/audio/live";
  import { t } from "$lib/i18n/index.svelte";
  import { Icon, Panel, Slider, Toggle } from "$lib/ui";
  import { Knob } from "$lib/ui/audio";
  import InfoHint from "./InfoHint.svelte";

  const MIN_DB = -24;
  const MAX_DB = 24;
  const STEP_DB = 0.5;
  const HINT_ICON_SIZE = 18;
  const GAUGE_SIZE = 150;

  const format = (db: number) => `${db > 0 ? "+" : ""}${db.toFixed(1)}`;
  const formatLevel = (db: number) => t("audio.levels.db", { value: db.toFixed(1) });

  const level = $derived(micHardware.level);
  const status = $derived(micHardware.status);
  const statusText = $derived(
    status === "unsupported" ? t("device.hw_level.unsupported") : status === "error" ? t("device.hw_level.error") : t("device.hw_level.no_device"),
  );
</script>

<Panel padding="md" aria-label={t("device.gain.title")}>
  <div class="grid">
    <section class="part" aria-label={t("device.gain.title")}>
      <div class="title-row">
        <h3 class="display">{t("device.gain.title")}</h3>
        <InfoHint title={t("device.gain.title")}>{t("device.gain.hint")}</InfoHint>
      </div>
      <div class="row">
        <div class="knob">
          <Knob
            size="md"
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
          <span class="caption">{t("device.hw_level.software")}</span>
        </div>
        <MicGauge size={GAUGE_SIZE} />
      </div>
    </section>

    <section class="part" aria-label={t("device.hw_level.title")}>
      <div class="title-row">
        <h3 class="display">{t("device.hw_level.title")}</h3>
        <InfoHint title={t("device.hw_level.title")}>
          {t("device.hw_level.hint")}
          {#if level}{t("device.hw_level.range", { min: level.min_db.toFixed(1), max: level.max_db.toFixed(1) })}.{/if}
        </InfoHint>
        {#if level}
          <span class="level-value mono">{formatLevel(level.db)}</span>
        {/if}
      </div>
      {#if level}
        <div class="slider">
          <Slider
            bubble="active"
            min={level.min_db}
            max={level.max_db}
            step={micHardware.uiStep}
            value={level.db}
            format={formatLevel}
            aria-label={t("device.hw_level.level")}
            oninput={(db) => micHardware.setLevelDb(db)}
          />
        </div>
        <Toggle checked={level.muted} hue="warn" label={t("device.hw_level.mute")} onchange={(muted) => micHardware.setMuted(muted)} />
      {:else}
        <p class="status"><Icon name="info" size={HINT_ICON_SIZE} />{statusText}</p>
      {/if}
    </section>
  </div>
</Panel>

<style>
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 20rem), 1fr));
    gap: var(--s-4) var(--s-6);
    align-items: start;
  }

  .part {
    display: grid;
    gap: var(--s-3);
    align-content: start;
    min-width: 0;
  }

  .title-row {
    display: flex;
    align-items: center;
    gap: var(--s-2);
  }

  .level-value {
    margin-inline-start: auto;
    color: var(--ink-soft);
    font-size: var(--fs-sm);
    font-weight: 600;
    white-space: nowrap;
  }

  .row {
    display: flex;
    align-items: center;
    justify-content: space-around;
    gap: var(--s-4);
    flex-wrap: wrap;
  }

  .knob {
    display: grid;
    justify-items: center;
    gap: var(--s-1);
  }

  .caption {
    color: var(--ink-soft);
    font-size: var(--fs-xs);
    text-align: center;
  }

  .slider {
    padding-top: var(--s-1);
  }

  .status {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    margin: 0;
    color: var(--ink-soft);
    font-size: var(--fs-sm);
  }
</style>
