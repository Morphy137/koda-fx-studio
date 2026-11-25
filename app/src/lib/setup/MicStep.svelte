<script lang="ts">
  // Quick setup, microphone: every active microphone (the one in use preselected), the K688
  // profile badge where it applies (recognised by USB VID/PID in the backend) and a live meter.
  // With no microphone yet (unplugged, or Windows still setting devices up after a driver
  // install) it keeps looking by itself and offers to look again; every backend call is async,
  // so a slow device never freezes the window.
  import { engine } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Badge, Button, Callout, Icon, Spinner } from "$lib/ui";
  import { LevelMeter } from "$lib/ui/audio";
  import Hero from "./Hero.svelte";
  import { firstRun } from "./first-run.svelte";

  /** How often the device list is read again while no microphone is found. */
  const SEARCH_MS = 3000;

  const microphones = $derived(engine.captureDevices.filter((device) => device.kind === "microphone"));
  const activeId = $derived(engine.activeMic?.id ?? null);
  const restartPending = $derived(firstRun.state?.cable === "reboot_pending");
  let searching = $state(false);

  async function lookAgain() {
    if (searching) return;
    searching = true;
    try {
      await Promise.all([engine.refreshDevices(), firstRun.refresh()]);
    } finally {
      searching = false;
    }
  }

  // The silent check: a change in what the system reports refreshes the engine's device list.
  $effect(() => {
    if (microphones.length > 0) return;
    const timer = setInterval(() => void firstRun.refresh(), SEARCH_MS);
    return () => clearInterval(timer);
  });

  function pick(id: string) {
    if (id !== activeId) void engine.selectDevice("capture_device_id", id);
  }
</script>

<div class="mic">
  <Hero icon="microphone" hue="orange" title={t("setup.mic.title")} body={t("setup.mic.body")} />

  {#if restartPending}
    <Callout variant="warn" icon="refresh">{t("setup.mic.restart_pending")}</Callout>
  {/if}

  {#if microphones.length === 0}
    <div class="none">
      <Spinner size={20} label={t("setup.mic.none")} />
      <div class="none-text">
        <strong>{t("setup.mic.none")}</strong>
        <span class="text-soft">{t("setup.mic.none_body")}</span>
      </div>
      <Button variant="soft" hue="neutral" size="sm" icon="refresh" loading={searching} onclick={() => void lookAgain()}>{t("setup.mic.retry")}</Button>
    </div>
  {:else}
    <div class="list" role="radiogroup" aria-label={t("setup.mic.title")}>
      {#each microphones as device (device.id)}
        <button
          type="button"
          role="radio"
          aria-checked={device.id === activeId}
          class={["option", device.id === activeId && "selected"]}
          disabled={engine.busy}
          onclick={() => pick(device.id)}
        >
          <Icon name={device.id === activeId ? "check" : "microphone"} size={18} />
          <span class="name">{device.name}</span>
          {#if device.profile === "fifine_k688"}<Badge hue="accent" size="sm" icon="star">{t("setup.mic.k688")}</Badge>{/if}
          {#if device.is_default}<Badge hue="neutral" size="sm">{t("setup.mic.default")}</Badge>{/if}
        </button>
      {/each}
    </div>
  {/if}

  <div class="meter">
    <span class="label">{t("setup.mic.meter_label")}</span>
    <LevelMeter orientation="horizontal" style="--length: 100%" rmsDb={engine.inputRmsDb} peakDb={engine.inputPeakDb} active={engine.running} aria-label={t("setup.mic.meter_label")} />
    {#if !engine.running}
      <div class="hint">
        <span class="text-soft">{t("setup.mic.engine_hint")}</span>
        <Button size="sm" icon="power" loading={engine.busy} onclick={() => void engine.start()}>{t("setup.mic.start_engine")}</Button>
      </div>
    {/if}
  </div>
</div>

<style>
  .mic {
    display: grid;
    gap: var(--s-4);
  }

  .list {
    display: grid;
    gap: var(--s-2);
  }

  .none {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-3);
    padding: var(--s-3);
    border-radius: var(--r-md);
    background: var(--surface);
  }

  .none-text {
    display: grid;
    flex: 1 1 220px;
    gap: var(--s-1);
    min-width: 0;
  }

  .option {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-2);
    padding: var(--s-3);
    border: 2px solid transparent;
    border-radius: var(--r-md);
    background: var(--surface);
    color: var(--ink);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .option.selected {
    border-color: var(--accent);
    background: var(--accent-soft);
  }

  .name {
    flex: 1 1 200px;
    min-width: 0;
  }

  .meter {
    display: grid;
    gap: var(--s-2);
  }

  .label {
    font-size: var(--fs-sm);
    font-weight: 600;
  }

  .hint {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-3);
  }
</style>
