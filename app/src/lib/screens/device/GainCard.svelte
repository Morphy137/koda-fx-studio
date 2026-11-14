<script lang="ts">
  // Input gain: a large knob beside the live gauge, so the gain can be set by watching the needle
  // reach the green zone.
  import { chain } from "$lib/audio";
  import { MicGauge } from "$lib/audio/live";
  import { t } from "$lib/i18n/index.svelte";
  import { Icon, Panel } from "$lib/ui";
  import { Knob } from "$lib/ui/audio";

  const MIN_DB = -24;
  const MAX_DB = 24;
  const STEP_DB = 0.5;
  const HINT_ICON_SIZE = 18;

  const format = (db: number) => `${db > 0 ? "+" : ""}${db.toFixed(1)}`;
</script>

<Panel padding="lg" aria-label={t("device.gain.title")}>
  <h3 class="display title">{t("device.gain.title")}</h3>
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

  .hint {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    margin-top: var(--s-3);
    color: var(--ink-soft);
    font-size: var(--fs-sm);
  }
</style>
