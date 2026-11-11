<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { LOCALES, getLocale, setLocale, t, type Locale } from "$lib/i18n/index.svelte";
  import MeterBar from "$lib/audio/MeterBar.svelte";
  import { formatMilliseconds } from "$lib/audio/format";
  import { cableModeLabel, engineStateLabel, errorLabel, eventLabel } from "$lib/audio/labels";
  import { AudioStore } from "$lib/audio/store.svelte";
  import type { AudioDevice } from "$lib/audio/types";

  interface AppInfo {
    version: string;
  }

  const INPUT_GAIN_MIN_DB = -24;
  const INPUT_GAIN_MAX_DB = 24;
  const MONITOR_GAIN_MIN_DB = -60;
  const MONITOR_GAIN_MAX_DB = 12;
  const GAIN_STEP_DB = 0.5;
  const EXCLUSIVE_MODE = "exclusive";
  const RUNNING_STATE = "running";

  const audio = new AudioStore();
  let version = $state("…");

  onMount(() => {
    void audio.init();
    void invoke<AppInfo>("app_info").then((info) => (version = info.version));
    return () => audio.dispose();
  });

  const engine = $derived(audio.snapshot?.engine ?? null);
  const captureDevices = $derived(audio.devices.filter((device) => device.flow === "capture"));
  const renderDevices = $derived(audio.devices.filter((device) => device.flow === "render"));
  const cableMode = $derived(engine?.cable?.mode ?? null);
  const cableIsNotExclusive = $derived(
    audio.running && cableMode !== null && cableMode !== EXCLUSIVE_MODE,
  );
  const engineIsRunning = $derived(engine?.state === RUNNING_STATE);
  const unavailable = $derived(t("audio.diagnostics.unavailable"));

  function onLocaleChange(event: Event) {
    setLocale((event.currentTarget as HTMLSelectElement).value as Locale);
  }

  function deviceLabel(device: AudioDevice): string {
    return device.is_default ? `${device.name} ${t("audio.devices.default_suffix")}` : device.name;
  }

  function selectedValue(event: Event): string | null {
    return (event.currentTarget as HTMLSelectElement).value || null;
  }

  function sliderValue(event: Event): number {
    return Number((event.currentTarget as HTMLInputElement).value);
  }

  function milliseconds(value: number | null | undefined): string {
    const text = formatMilliseconds(value);
    return text === null ? unavailable : t("audio.diagnostics.ms", { value: text });
  }
</script>

<main class="shell">
  <header>
    <h1>{t("app.title")}</h1>
    <p class="subtitle">{t("app.subtitle")}</p>
  </header>

  {#if audio.error}
    <div class="notice error" role="alert">
      <span>{errorLabel(audio.error)}</span>
      <button type="button" onclick={() => audio.dismissError()}>{t("audio.error.dismiss")}</button>
    </div>
  {/if}

  <section class="card" aria-labelledby="engine-heading">
    <h2 id="engine-heading">{t("audio.engine.title")}</h2>
    <div class="row">
      <button type="button" class="primary" disabled={audio.busy} onclick={() => audio.toggleEngine()}>
        {#if audio.busy}
          {t("audio.engine.working")}
        {:else if audio.running}
          {t("audio.engine.stop")}
        {:else}
          {t("audio.engine.start")}
        {/if}
      </button>
      <span class="state" class:ok={engineIsRunning} role="status">
        {t("audio.engine.state_label")}:
        {engineStateLabel(engine?.state ?? "stopped")}
      </span>
    </div>
    {#if engine?.failure}
      <p class="notice error">{t("audio.engine.failure", { description: engine.failure.description })}</p>
    {/if}
    {#if engine?.hardware_muted}
      <p class="notice warning" role="status">{t("audio.mic.muted")}</p>
    {/if}
    {#if cableIsNotExclusive}
      <p class="notice warning" role="alert">{t("audio.warning.shared_cable")}</p>
    {/if}
  </section>

  <section class="card" aria-labelledby="devices-heading">
    <h2 id="devices-heading">{t("audio.devices.title")}</h2>
    <div class="grid">
      <label for="device-capture">{t("audio.devices.microphone")}</label>
      <select
        id="device-capture"
        disabled={audio.busy}
        value={audio.settings.capture_device_id ?? ""}
        onchange={(event) => audio.selectDevice("capture_device_id", selectedValue(event))}
      >
        <option value="">{t("audio.devices.automatic")}</option>
        {#each captureDevices as device (device.id)}
          <option value={device.id}>{deviceLabel(device)}</option>
        {/each}
      </select>

      <label for="device-cable">{t("audio.devices.cable")}</label>
      <select
        id="device-cable"
        disabled={audio.busy}
        value={audio.settings.cable_device_id ?? ""}
        onchange={(event) => audio.selectDevice("cable_device_id", selectedValue(event))}
      >
        <option value="">{t("audio.devices.automatic")}</option>
        {#each renderDevices as device (device.id)}
          <option value={device.id}>{deviceLabel(device)}</option>
        {/each}
      </select>

      <label for="device-monitor">{t("audio.devices.monitor")}</label>
      <select
        id="device-monitor"
        disabled={audio.busy}
        value={audio.settings.monitor_device_id ?? ""}
        onchange={(event) => audio.selectDevice("monitor_device_id", selectedValue(event))}
      >
        <option value="">{t("audio.devices.automatic")}</option>
        {#each renderDevices as device (device.id)}
          <option value={device.id}>{deviceLabel(device)}</option>
        {/each}
      </select>
    </div>
    <button type="button" onclick={() => audio.refreshDevices()}>{t("audio.devices.refresh")}</button>
  </section>

  <section class="card" aria-labelledby="levels-heading">
    <h2 id="levels-heading">{t("audio.levels.title")}</h2>
    <MeterBar label={t("audio.levels.input")} level={engine?.input ?? null} />
    <MeterBar label={t("audio.levels.output")} level={engine?.output ?? null} />
    <p class="muted">
      {t("audio.cable.mode_label")}:
      {cableMode === null ? unavailable : cableModeLabel(cableMode)}
    </p>
  </section>

  <section class="card" aria-labelledby="controls-heading">
    <h2 id="controls-heading">{t("audio.controls.title")}</h2>
    <div class="grid">
      <label for="input-gain">
        {t("audio.input_gain.label")}: {t("audio.levels.db", { value: audio.settings.input_gain_db.toFixed(1) })}
      </label>
      <input
        id="input-gain"
        type="range"
        min={INPUT_GAIN_MIN_DB}
        max={INPUT_GAIN_MAX_DB}
        step={GAIN_STEP_DB}
        value={audio.settings.input_gain_db}
        oninput={(event) => audio.setInputGainDb(sliderValue(event))}
      />

      <label for="monitor-enabled">{t("audio.monitor.enabled")}</label>
      <input
        id="monitor-enabled"
        type="checkbox"
        checked={audio.settings.monitor_enabled}
        onchange={(event) => audio.setMonitorEnabled(event.currentTarget.checked)}
      />

      <label for="monitor-volume">
        {t("audio.monitor.volume")}: {t("audio.levels.db", { value: audio.settings.monitor_gain_db.toFixed(1) })}
      </label>
      <input
        id="monitor-volume"
        type="range"
        min={MONITOR_GAIN_MIN_DB}
        max={MONITOR_GAIN_MAX_DB}
        step={GAIN_STEP_DB}
        value={audio.settings.monitor_gain_db}
        oninput={(event) => audio.setMonitorGainDb(sliderValue(event))}
      />
    </div>
    <p class="muted">{t("audio.monitor.hint")}</p>
  </section>

  <section class="card" aria-labelledby="diagnostics-heading">
    <h2 id="diagnostics-heading">{t("audio.diagnostics.title")}</h2>
    <dl class="stats">
      <dt>{t("audio.diagnostics.latency_cable")}</dt>
      <dd>{milliseconds(engine?.latency.cable_ms)}</dd>
      <dt>{t("audio.diagnostics.latency_monitor")}</dt>
      <dd>{milliseconds(engine?.latency.monitor_ms)}</dd>
      <dt>{t("audio.diagnostics.underruns_cable")}</dt>
      <dd>{engine?.cable_path.underruns ?? unavailable}</dd>
      <dt>{t("audio.diagnostics.underruns_monitor")}</dt>
      <dd>{engine?.monitor_path.underruns ?? unavailable}</dd>
      <dt>{t("audio.diagnostics.discontinuities")}</dt>
      <dd>{engine?.capture_discontinuities ?? unavailable}</dd>
    </dl>
    {#if audio.recentEvents.length > 0}
      <h3>{t("audio.diagnostics.events")}</h3>
      <ul class="events">
        {#each audio.recentEvents as event, index (index)}
          <li>{eventLabel(event)}</li>
        {/each}
      </ul>
    {/if}
  </section>

  <footer>
    <span>{t("app.version", { version })}</span>
    <label>
      {t("ui.language")}
      <select value={getLocale()} onchange={onLocaleChange}>
        {#each Object.keys(LOCALES) as locale}
          <option value={locale}>{locale.toUpperCase()}</option>
        {/each}
      </select>
    </label>
  </footer>
</main>

<style>
  :global(:root) {
    --bg: #0e0f13;
    --surface: #171920;
    --text: #eef0f5;
    --muted: #8a90a2;
    --accent: #3ddc84;
    --warning: #f0b429;
    --danger: #ff6b6b;
    font-family: "Segoe UI Variable", "Segoe UI", Inter, sans-serif;
    color: var(--text);
    background: var(--bg);
  }

  :global(body) {
    margin: 0;
  }

  .shell {
    max-width: 46rem;
    margin: 0 auto;
    padding: 1.5rem 1rem 2rem;
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }

  header {
    text-align: center;
  }

  h1 {
    margin: 0;
    font-size: 2rem;
    letter-spacing: -0.02em;
  }

  h2 {
    margin: 0 0 0.75rem;
    font-size: 1rem;
  }

  h3 {
    margin: 0.75rem 0 0.25rem;
    font-size: 0.875rem;
  }

  .subtitle,
  .muted,
  footer {
    color: var(--muted);
  }

  .subtitle {
    margin: 0.25rem 0 0;
  }

  .card {
    padding: 1rem 1.25rem;
    border-radius: 12px;
    background: var(--surface);
    border: 1px solid #2a2d38;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .row {
    display: flex;
    align-items: center;
    gap: 1rem;
  }

  .grid {
    display: grid;
    grid-template-columns: 14rem 1fr;
    align-items: center;
    gap: 0.6rem 1rem;
  }

  .grid input[type="checkbox"] {
    justify-self: start;
  }

  .stats {
    display: grid;
    grid-template-columns: 14rem 1fr;
    gap: 0.25rem 1rem;
    margin: 0;
  }

  .stats dt {
    color: var(--muted);
  }

  .stats dd {
    margin: 0;
    font-variant-numeric: tabular-nums;
  }

  .events {
    margin: 0;
    padding-left: 1.2rem;
    color: var(--muted);
    font-size: 0.85rem;
  }

  .notice {
    margin: 0;
    padding: 0.5rem 0.75rem;
    border-radius: 8px;
    border: 1px solid var(--warning);
    background: color-mix(in srgb, var(--warning) 12%, transparent);
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 1rem;
  }

  .notice.error {
    border-color: var(--danger);
    background: color-mix(in srgb, var(--danger) 12%, transparent);
  }

  .state.ok {
    color: var(--accent);
  }

  button,
  select {
    background: var(--surface);
    color: var(--text);
    border: 1px solid #2a2d38;
    border-radius: 6px;
    padding: 0.35rem 0.75rem;
    font: inherit;
  }

  button {
    cursor: pointer;
    align-self: flex-start;
  }

  button:disabled {
    cursor: default;
    opacity: 0.6;
  }

  button.primary {
    min-width: 7rem;
    border-color: var(--accent);
  }

  footer {
    display: flex;
    gap: 1.5rem;
    align-items: center;
    justify-content: center;
    font-size: 0.875rem;
  }

  footer select {
    margin-left: 0.5rem;
    padding: 0.2rem 0.4rem;
  }
</style>
