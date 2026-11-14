<script lang="ts">
  // The software mute in the title bar. The microphone's own (hardware) mute is a separate chip
  // so the two never look alike: the button is the app's switch, the chip is the device's state.
  import { engine } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Badge, Button } from "$lib/ui";
  import { tip } from "./tip";

  const SHORTCUT = "Ctrl+M";

  const muted = $derived(engine.muted);
  const actionLabel = $derived(muted ? t("titlebar.unmute") : t("titlebar.mute"));
</script>

<div class="group">
  {#if engine.hardwareMuted}
    <span class="chip" {@attach tip({ text: t("titlebar.hardware_muted_hint") })}>
      <Badge hue="warn" icon="microphone-off" size="md">{t("titlebar.hardware_muted")}</Badge>
    </span>
  {/if}
  <Button
    class="mute-btn"
    size="sm"
    hue={muted ? "danger" : "ok"}
    icon={muted ? "microphone-off" : "microphone"}
    aria-pressed={muted}
    aria-label={actionLabel}
    onclick={() => engine.toggleMuted()}
    {@attach tip({ text: actionLabel, shortcut: SHORTCUT })}
  >
    {muted ? t("titlebar.muted") : t("titlebar.live")}
  </Button>
</div>

<style>
  .group {
    display: inline-flex;
    align-items: center;
    gap: var(--s-2);
  }

  .group :global(.mute-btn) {
    --lift: var(--lift-1);
  }

  .chip {
    display: inline-flex;
    align-items: center;
    animation: chip-in var(--dur-3) var(--ease-spring);
  }

  @keyframes chip-in {
    from {
      opacity: 0;
      transform: translateX(8px) scale(0.9);
    }
  }
</style>
