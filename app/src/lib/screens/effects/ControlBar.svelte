<script lang="ts">
  // Top control bar of Effects: Master FX and Monitor panels sharing one height and layout
  // (icon, title, status chip, info popover and switch).
  import { chain, engine } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Badge, Icon, IconButton, Panel, Popover, Toggle, hueStyle } from "$lib/ui";

  const ICON_SIZE = 24;
  const POPOVER_ICON_SIZE = 18;

  const monitoring = $derived(engine.settings.monitor_enabled);
  const fxEnabled = $derived(chain.fxEnabled);
  const masterHue = $derived(fxEnabled ? "purple" : "neutral");
  const monitorHue = $derived(monitoring ? "blue" : "neutral");

  let masterInfoAnchor = $state<HTMLButtonElement | undefined>(undefined);
  let masterInfoOpen = $state(false);
  let monitorInfoAnchor = $state<HTMLButtonElement | undefined>(undefined);
  let monitorInfoOpen = $state(false);
</script>

<Panel padding="md" aria-label={t("effects.master.title")}>
  <div class="bar">
    <div class="block">
      <span class="icon-box" style={hueStyle(masterHue)} aria-hidden="true">
        <Icon name="fx-master" size={ICON_SIZE} />
      </span>
      <div class="title-row">
        <span class="display title">{t("effects.master.title")}</span>
        <Badge
          hue={masterHue}
          variant={fxEnabled ? "solid" : "soft"}
          size="sm"
          dot
        >
          {fxEnabled ? t("effects.master.active") : t("effects.master.bypassed")}
        </Badge>
      </div>
      <div class="controls">
        <IconButton
          bind:ref={masterInfoAnchor}
          icon="info"
          size="sm"
          variant="ghost"
          hue="neutral"
          label={t("presets.info_label", { name: t("effects.master.title") })}
          aria-expanded={masterInfoOpen}
          aria-haspopup="dialog"
          onclick={() => (masterInfoOpen = !masterInfoOpen)}
        />
        <Toggle
          hue="purple"
          size="md"
          checked={fxEnabled}
          aria-label={t("effects.master.toggle_label")}
          onchange={(enabled) => void chain.setFxEnabled(enabled)}
        />
      </div>

      <Popover
        bind:open={masterInfoOpen}
        anchor={masterInfoAnchor ?? null}
        placement="bottom-end"
        arrow
        label={t("presets.info_label", { name: t("effects.master.title") })}
      >
        <div class="info-popover">
          <div class="popover-head" style={hueStyle("purple")}>
            <span class="popover-icon" aria-hidden="true">
              <Icon name="fx-master" size={POPOVER_ICON_SIZE} />
            </span>
            <span class="display popover-title">{t("effects.master.title")}</span>
          </div>
          <p class="popover-desc">{t("effects.master.description")}</p>
        </div>
      </Popover>
    </div>

    <div class="block">
      <span class="icon-box" style={hueStyle(monitorHue)} aria-hidden="true">
        <Icon name="headphones" size={ICON_SIZE} />
      </span>
      <div class="title-row">
        <span class="display title">{t("audio.monitor.enabled")}</span>
        <Badge
          hue={monitoring ? "ok" : "neutral"}
          variant={monitoring ? "solid" : "soft"}
          size="sm"
          dot
        >
          {monitoring ? t("effects.monitor.on") : t("effects.monitor.off")}
        </Badge>
      </div>
      <div class="controls">
        <IconButton
          bind:ref={monitorInfoAnchor}
          icon="info"
          size="sm"
          variant="ghost"
          hue="neutral"
          label={t("presets.info_label", { name: t("audio.monitor.enabled") })}
          aria-expanded={monitorInfoOpen}
          aria-haspopup="dialog"
          onclick={() => (monitorInfoOpen = !monitorInfoOpen)}
        />
        <Toggle
          hue="blue"
          size="md"
          checked={monitoring}
          aria-label={t("audio.monitor.enabled")}
          onchange={(enabled) => void engine.setMonitorEnabled(enabled)}
        />
      </div>

      <Popover
        bind:open={monitorInfoOpen}
        anchor={monitorInfoAnchor ?? null}
        placement="bottom-end"
        arrow
        label={t("presets.info_label", { name: t("audio.monitor.enabled") })}
      >
        <div class="info-popover">
          <div class="popover-head" style={hueStyle("blue")}>
            <span class="popover-icon" aria-hidden="true">
              <Icon name="headphones" size={POPOVER_ICON_SIZE} />
            </span>
            <span class="display popover-title">{t("audio.monitor.enabled")}</span>
          </div>
          <p class="popover-desc">{t("effects.monitor.hint")}</p>
        </div>
      </Popover>
    </div>
  </div>
</Panel>

<style>
  .bar {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: var(--s-4);
    align-items: stretch;
  }

  .block {
    display: flex;
    align-items: center;
    gap: var(--s-3);
    min-width: 0;
    min-height: 68px;
    padding: var(--s-3) var(--s-4);
    border-radius: var(--r-lg);
    background: var(--surface-2);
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

  .title-row {
    display: flex;
    flex: 1;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-2);
    min-width: 0;
  }

  .title {
    font-size: var(--fs-lg);
  }

  .controls {
    display: flex;
    flex: none;
    align-items: center;
    gap: var(--s-2);
  }

  .info-popover {
    display: grid;
    gap: var(--s-3);
    min-width: 220px;
    max-width: 280px;
  }

  .popover-head {
    display: inline-flex;
    align-items: center;
    gap: var(--s-2);
    justify-self: start;
    padding: var(--s-1) var(--s-3) var(--s-1) var(--s-2);
    border-radius: var(--r-pill);
    background: var(--c);
    color: var(--on-c);
  }

  .popover-icon {
    display: grid;
    place-items: center;
    flex: none;
  }

  .popover-title {
    padding-top: 0.15em;
    font-size: var(--fs-md);
  }

  .popover-desc {
    font-size: var(--fs-sm);
    line-height: 1.45;
    color: var(--ink);
  }

  @media (max-width: 900px) {
    .bar {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
