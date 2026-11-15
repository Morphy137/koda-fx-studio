<script lang="ts">
  // Top control bar of Effects: prominent Master FX switch and a Monitor My Voice toggle with clear
  // status indicators so the user can audition character voices in real time.
  import { chain, engine } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Badge, Button, Icon, Panel, Toggle, hueStyle } from "$lib/ui";

  const MASTER_ICON_SIZE = 24;

  const monitoring = $derived(engine.settings.monitor_enabled);
  const fxEnabled = $derived(chain.fxEnabled);
</script>

<Panel padding="md" aria-label={t("effects.master.title")}>
  <div class="bar">
    <div class="block master">
      <span
        class="icon-box"
        style={hueStyle(fxEnabled ? "purple" : "neutral")}
        aria-hidden="true"
      >
        <Icon name="fx-master" size={MASTER_ICON_SIZE} />
      </span>
      <div class="copy">
        <div class="title-row">
          <span class="display title">{t("effects.master.title")}</span>
          <Badge hue={fxEnabled ? "purple" : "neutral"} variant={fxEnabled ? "solid" : "soft"} size="sm" dot>
            {fxEnabled ? t("effects.master.active") : t("effects.master.bypassed")}
          </Badge>
        </div>
        <p class="desc">{t("effects.master.description")}</p>
      </div>
      <Toggle
        hue="purple"
        size="md"
        checked={fxEnabled}
        aria-label={t("effects.master.toggle_label")}
        onchange={(enabled) => void chain.setFxEnabled(enabled)}
      />
    </div>

    <div class="block monitor">
      <div class="monitor-actions">
        <Button
          variant={monitoring ? "solid" : "soft"}
          hue="blue"
          size="md"
          icon="headphones"
          aria-pressed={monitoring}
          onclick={() => void engine.setMonitorEnabled(!monitoring)}
        >
          {t("audio.monitor.enabled")}
        </Button>
        <Badge hue={monitoring ? "ok" : "neutral"} variant={monitoring ? "solid" : "soft"} size="sm" dot>
          {monitoring ? t("effects.monitor.on") : t("effects.monitor.off")}
        </Badge>
      </div>
      <p class="desc">{t("effects.monitor.hint")}</p>
    </div>
  </div>
</Panel>

<style>
  .bar {
    display: grid;
    grid-template-columns: minmax(0, 1.15fr) minmax(0, 1fr);
    gap: var(--s-4);
    align-items: center;
  }

  .block {
    display: flex;
    align-items: center;
    gap: var(--s-4);
    min-width: 0;
    padding: var(--s-3) var(--s-4);
    border-radius: var(--r-lg);
    background: var(--surface-2);
  }

  .monitor {
    flex-direction: column;
    align-items: flex-start;
    gap: var(--s-2);
  }

  .monitor-actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-3);
  }

  .icon-box {
    display: grid;
    flex: none;
    place-items: center;
    width: 44px;
    height: 44px;
    border-radius: var(--r-md);
    background: var(--c);
    color: var(--on-c);
    box-shadow: 0 var(--lift-2) 0 var(--c-deep);
    transition:
      background-color var(--dur-2) var(--ease-out),
      color var(--dur-2) var(--ease-out);
  }

  .copy {
    display: grid;
    flex: 1;
    gap: var(--s-1);
    min-width: 0;
  }

  .title-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-2);
  }

  .title {
    font-size: var(--fs-lg);
  }

  .desc {
    font-size: var(--fs-sm);
    line-height: 1.35;
    color: var(--ink-soft);
  }

  @media (max-width: 900px) {
    .bar {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
