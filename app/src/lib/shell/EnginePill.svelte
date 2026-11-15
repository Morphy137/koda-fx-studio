<script lang="ts">
  // Compact engine status for the title bar: a coloured pill with an icon and one word. It is
  // also the live region that announces state changes to assistive technology.
  import { engine, engineStateLabel } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Icon, Spinner, hueStyle, type Hue, type IconName } from "$lib/ui";
  import { tip } from "./tip";

  interface StateVisual {
    hue: Hue;
    icon: IconName | null;
  }

  const ICON_SIZE = 14;
  const STOPPED = "stopped";
  const VISUALS: Record<string, StateVisual> = {
    running: { hue: "green", icon: "play" },
    starting: { hue: "blue", icon: null },
    reconnecting: { hue: "yellow", icon: "refresh" },
    stopped: { hue: "neutral", icon: "stop" },
    failed: { hue: "red", icon: "error" },
  };

  const state = $derived(engine.engineState ?? STOPPED);
  const visual = $derived(VISUALS[state] ?? VISUALS[STOPPED]);
  const label = $derived(engineStateLabel(state));
</script>

<div
  class={["pill", state]}
  style={hueStyle(visual.hue)}
  role="status"
  aria-live="polite"
  aria-label={t("titlebar.engine", { state: label })}
  {@attach tip({ text: t("titlebar.engine", { state: label }) })}
>
  {#if visual.icon}
    <span class="icon" class:spin={state === "reconnecting"}><Icon name={visual.icon} size={ICON_SIZE} /></span>
  {:else}
    <Spinner size={ICON_SIZE} />
  {/if}
  <span class="text display-sm">{label}</span>
</div>

<style>
  .pill {
    display: inline-flex;
    align-items: center;
    gap: var(--s-1);
    height: var(--titlebar-pill-height);
    padding: 0 var(--s-2);
    border-radius: var(--r-pill);
    background: var(--c);
    color: var(--on-c);
    line-height: 1;
    box-shadow: 0 var(--lift-1) 0 var(--c-deep);
    white-space: nowrap;
    transition:
      background-color var(--dur-3) var(--ease-out),
      color var(--dur-3) var(--ease-out),
      box-shadow var(--dur-3) var(--ease-out);
  }

  .text {
    font-size: var(--fs-sm);
    line-height: 1;
    text-box: trim-both cap alphabetic;
  }

  .icon {
    display: grid;
    animation: pill-pop var(--dur-3) var(--ease-spring);
  }

  .spin {
    animation: ui-spin var(--dur-loop) linear infinite;
  }

  @keyframes pill-pop {
    from {
      transform: scale(0.4) rotate(-30deg);
      opacity: 0;
    }
  }
</style>
