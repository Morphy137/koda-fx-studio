<script lang="ts">
  // The open/closed lamp of the gate.
  import { engine } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";

  const open = $derived(engine.meters?.gate.open ?? false);
</script>

<span class={["lamp display-sm", open && "open"]} role="status">
  <span class="bulb" aria-hidden="true"></span>
  <span class="state">
    <span class="sizer" aria-hidden="true">{t("audio.meter.gate_open")}</span>
    <span class="sizer" aria-hidden="true">{t("audio.meter.gate_closed")}</span>
    <span class="text">{open ? t("audio.meter.gate_open") : t("audio.meter.gate_closed")}</span>
  </span>
</span>

<style>
  .lamp {
    display: inline-flex;
    align-items: center;
    gap: var(--s-2);
    padding: var(--s-1) var(--s-3) var(--s-1) var(--s-2);
    border-radius: var(--r-pill);
    background: var(--sunken-2);
    color: var(--on-sunken-soft);
    font-size: var(--fs-xs);
    transition:
      background-color var(--dur-2) var(--ease-out),
      color var(--dur-2) var(--ease-out);
  }

  .bulb {
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: currentColor;
    opacity: 0.5;
    transition:
      opacity var(--dur-2) var(--ease-out),
      box-shadow var(--dur-2) var(--ease-out);
  }

  .open {
    background: var(--c);
    color: var(--on-c);
  }

  .open .bulb {
    opacity: 1;
    box-shadow: 0 0 0 3px color-mix(in srgb, currentColor 30%, transparent);
  }

  .state {
    display: grid;
    justify-items: center;
  }

  .sizer {
    grid-area: 1 / 1;
    visibility: hidden;
    height: 0;
    overflow: hidden;
  }

  .text {
    grid-area: 1 / 1;
  }
</style>
