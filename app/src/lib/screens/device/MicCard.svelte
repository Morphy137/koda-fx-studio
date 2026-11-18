<script lang="ts">
  // The active microphone's card: its real name, whether a microphone is in use, the model-specific
  // extras (only for a known model such as the K688) and which mode each audio stream runs in.
  import { cableModeLabel, engine, streamRoleLabel } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Badge, Icon, Panel } from "$lib/ui";

  const ICON_SIZE = 40;
  const STREAM_ROLES = ["capture", "cable", "monitor"] as const;

  const modes = $derived({
    capture: engine.captureMode,
    cable: engine.cableMode,
    monitor: engine.monitorMode,
  });

  const mic = $derived(engine.activeMic);
  /** The K688 touch-mute is only reported for models known to expose it. */
  const reportsHardwareMute = $derived(engine.micProfile === "fifine_k688");
</script>

<Panel tone="sunken" padding="lg" aria-label={t("device.mic.title")}>
  <div class="card">
    <span class={["mic", mic && "present"]} aria-hidden="true">
      <Icon name={engine.hardwareMuted ? "microphone-off" : "microphone"} size={ICON_SIZE} />
    </span>
    <div class="info">
      <h3 class="display">{mic ? mic.name : t("device.mic.title")}</h3>
      <div class="badges">
        <Badge hue={mic ? "ok" : "danger"} icon={mic ? "check" : "error"}>
          {mic ? t("device.mic.in_use") : t("device.mic.missing")}
        </Badge>
        {#if engine.micProfile}
          <Badge hue="neutral" variant="soft" icon="microphone">{t(`device.profile.${engine.micProfile}`)}</Badge>
        {/if}
        {#if reportsHardwareMute}
          <Badge hue={engine.hardwareMuted ? "warn" : "neutral"} variant={engine.hardwareMuted ? "solid" : "soft"} icon={engine.hardwareMuted ? "microphone-off" : "microphone"}>
            {engine.hardwareMuted ? t("titlebar.hardware_muted") : t("device.mic.unmuted")}
          </Badge>
        {/if}
      </div>
      {#if reportsHardwareMute}
        <p class="note">{t("device.mic.k688_touch_mute_note")}</p>
      {/if}
    </div>
  </div>
  <ul class="modes" role="list" aria-label={t("device.mic.modes")}>
    {#each STREAM_ROLES as role (role)}
      <li class="mode">
        <span class="role display-sm">{streamRoleLabel(role)}</span>
        <span class={["value", modes[role] === "exclusive" && "exclusive"]}>
          {modes[role] ? cableModeLabel(modes[role]) : t("audio.diagnostics.unavailable")}
        </span>
      </li>
    {/each}
  </ul>
</Panel>

<style>
  .card {
    display: flex;
    align-items: center;
    gap: var(--s-4);
  }

  .mic {
    display: grid;
    flex: none;
    place-items: center;
    width: 72px;
    height: 72px;
    border-radius: var(--r-xl);
    background: var(--sunken-2);
    color: var(--on-sunken-soft);
    transition:
      background-color var(--dur-3) var(--ease-out),
      color var(--dur-3) var(--ease-out);
  }

  .present {
    background: var(--ok);
    color: var(--on-ok);
  }

  .info {
    display: grid;
    gap: var(--s-2);
  }

  .note {
    margin: 0;
    color: var(--on-sunken-soft);
    font-size: var(--fs-xs);
  }

  .badges {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s-2);
  }

  .modes {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: var(--s-2);
    margin: var(--s-4) 0 0;
    padding: 0;
    list-style: none;
  }

  .mode {
    display: grid;
    gap: var(--s-1);
    padding: var(--s-2) var(--s-3);
    border-radius: var(--r-md);
    background: var(--sunken-2);
  }

  .role {
    color: var(--on-sunken-soft);
    font-size: var(--fs-xs);
  }

  .value {
    font-size: var(--fs-sm);
    font-weight: 600;
  }

  .exclusive {
    color: var(--ok);
  }
</style>
