<script lang="ts">
  // The hero block of Home: the big start/stop and mute keys, the engine state, the virtual-cable
  // status (an icon chip that becomes a warning when the cable is not exclusive) and monitoring.
  import { engine, engineStateLabel } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Button, Callout, Chip, IconButton, Panel } from "$lib/ui";
  import { Knob } from "$lib/ui/audio";
  import TransportButton from "./TransportButton.svelte";

  const MONITOR_MIN_DB = -60;
  const MONITOR_MAX_DB = 12;
  const MONITOR_STEP_DB = 0.5;
  const MONITOR_DEFAULT_DB = 0;
  const STOPPED = "stopped";
  const MUTE_SHORTCUT = "Ctrl+M";

  const state = $derived(engine.engineState ?? STOPPED);
  const stateLabel = $derived(engineStateLabel(state));
  const cableReady = $derived(engine.running && engine.cableMode !== null);
  const muted = $derived(engine.muted);
  const monitoring = $derived(engine.settings.monitor_enabled);
  const feedbackDetected = $derived(engine.feedback?.detected ?? false);
  const feedbackDucked = $derived(engine.feedback?.ducked ?? false);
  const outputRisk = $derived(engine.monitorOutputRisk);
</script>

<Panel padding="md" class="hero-block" aria-label={t("home.transport.label")}>
  <div class="row">
    <TransportButton
      icon={engine.running ? "stop" : "play"}
      hue={engine.running ? "blue" : "green"}
      caption={engine.running ? t("common.stop") : t("common.start")}
      loading={engine.busy}
      aria-label={engine.running ? t("audio.engine.stop") : t("audio.engine.start")}
      onclick={() => void engine.toggleEngine()}
    />
    <TransportButton
      icon={muted ? "microphone-off" : "microphone"}
      hue={muted ? "danger" : "accent"}
      caption={muted ? t("titlebar.muted") : t("titlebar.live")}
      pressed={muted}
      aria-label={muted ? t("titlebar.unmute") : t("titlebar.mute")}
      aria-keyshortcuts={MUTE_SHORTCUT}
      onclick={() => void engine.toggleMuted()}
    />
    <div class="state">
      <p class={["display state-word", state]}>
        <span class="dot" aria-hidden="true"></span>{stateLabel}
      </p>
      <Chip hue={engine.cableNotExclusive ? "warn" : cableReady ? "ok" : "neutral"} icon="usb">
        {cableReady ? t("home.cable.ready") : t("home.cable.missing")}
      </Chip>
    </div>
    <div class="monitor">
      <IconButton
        icon="headphones"
        label={t("audio.monitor.enabled")}
        pressed={monitoring}
        hue="blue"
        variant={monitoring ? "solid" : "soft"}
        size="md"
        onclick={() => void engine.setMonitorEnabled(!monitoring)}
      />
      <Knob
        size="sm"
        wheel={false}
        hue="blue"
        min={MONITOR_MIN_DB}
        max={MONITOR_MAX_DB}
        step={MONITOR_STEP_DB}
        defaultValue={MONITOR_DEFAULT_DB}
        bipolar
        origin={MONITOR_DEFAULT_DB}
        value={engine.settings.monitor_gain_db}
        disabled={!monitoring}
        ariaLabel={t("audio.monitor.volume")}
        editLabel={t("common.type_value")}
        format={(db) => t("audio.unit.db", { value: `${db > 0 ? "+" : ""}${db.toFixed(0)}` })}
        oninput={(db) => engine.setMonitorGainDb(db)}
      />
    </div>
  </div>

  {#if feedbackDetected}
    <Callout variant="danger" class="feedback-note">
      <span>{t(feedbackDucked ? "feedback.live.body_ducked" : "feedback.live.body")}</span>
      <span class="feedback-actions">
        <Button size="sm" onclick={() => void engine.acknowledgeFeedback()}>{t("feedback.fix.dismiss")}</Button>
        <Button size="sm" onclick={() => void engine.fixFeedbackByLoweringMonitor()}>{t("feedback.fix.monitor_lower")}</Button>
        <Button size="sm" onclick={() => void engine.fixFeedbackByTurningMonitorOff()}>{t("feedback.fix.monitor_off")}</Button>
      </span>
    </Callout>
  {:else if outputRisk}
    <Callout variant="warn" class="feedback-note">{t(`feedback.risk.${outputRisk === "speakers" || outputRisk === "mic_device" ? outputRisk : "unknown"}`)}</Callout>
  {/if}

  {#if engine.cableNotExclusive}
    <Callout variant="warn" class="cable-warning">{t("audio.warning.shared_cable")}</Callout>
  {/if}
</Panel>

<style>
  :global(.feedback-note) {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--s-2);
  }

  .feedback-actions {
    display: inline-flex;
    flex-wrap: wrap;
    gap: var(--s-2);
  }

  :global(.hero-block) {
    display: flex;
    flex-direction: column;
    justify-content: center;
    height: 100%;
  }

  /* One row: keys, engine state, then monitoring pushed to the end; it wraps before it clips. */
  .row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--s-3) var(--s-4);
  }

  .state {
    display: grid;
    flex: 1;
    gap: var(--s-2);
    justify-items: start;
    min-width: 112px;
  }

  .state-word {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    font-size: var(--fs-xl);
  }

  .dot {
    width: 12px;
    height: 12px;
    border-radius: var(--r-pill);
    background: var(--ink-faint);
    transition: background-color var(--dur-3) var(--ease-out);
  }

  .running .dot {
    background: var(--ok);
    animation: ui-pulse calc(var(--dur-loop) * 2) ease-in-out infinite;
  }

  .starting .dot,
  .reconnecting .dot {
    background: var(--warn);
  }

  .failed .dot {
    background: var(--danger);
  }

  :global(.cable-warning) {
    margin-top: var(--s-3);
  }

  .monitor {
    display: flex;
    align-items: flex-start;
    gap: var(--s-2);
    margin-left: auto;
  }

  .monitor :global(.knob) {
    /* Align the dial's centre with the IconButton's centre; the readout hangs below. */
    margin-top: calc((var(--ctl-md) - var(--dial)) / 2);
  }
</style>
