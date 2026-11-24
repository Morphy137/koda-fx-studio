<script lang="ts">
  // Quick setup, microphone: every active microphone (the one in use preselected), the K688
  // profile badge where it applies (recognised by USB VID/PID in the backend) and a live meter.
  import { engine } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Badge, Button, Icon } from "$lib/ui";
  import { LevelMeter } from "$lib/ui/audio";
  import Hero from "./Hero.svelte";

  const microphones = $derived(engine.captureDevices.filter((device) => device.kind === "microphone"));
  const activeId = $derived(engine.activeMic?.id ?? null);

  function pick(id: string) {
    if (id !== activeId) void engine.selectDevice("capture_device_id", id);
  }
</script>

<div class="mic">
  <Hero icon="microphone" hue="orange" title={t("setup.mic.title")} body={t("setup.mic.body")} />

  {#if microphones.length === 0}
    <p class="text-soft">{t("setup.mic.none")}</p>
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
