<script lang="ts">
  // "Learn silence": a two-step button. Press it, stay quiet while it listens (rings pulse and a
  // timer counts), press it again to finish; the backend then moves the threshold above the room
  // noise it heard. Announcements go to a live region for screen readers.
  import { chain, engine } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Button, Chip, tooltip } from "$lib/ui";

  const TICK_MS = 1000;
  const DECIMALS = 1;

  const learning = $derived(engine.meters?.gate.learning ?? false);
  const floor = $derived(engine.meters?.gate.learned_floor_db ?? null);
  const available = $derived(engine.running && chain.moduleEnabled("gate") !== false);
  let seconds = $state(0);
  let finished = $state(false);

  $effect(() => {
    if (!learning) return;
    finished = false;
    seconds = 0;
    const timer = setInterval(() => (seconds += 1), TICK_MS);
    return () => {
      clearInterval(timer);
      finished = true;
    };
  });

  const status = $derived(
    learning
      ? t("audio.gate.learn_running")
      : finished && floor !== null
        ? t("audio.gate.learned_floor", { value: floor.toFixed(DECIMALS) })
        : "",
  );

  function press() {
    void chain.gateLearn(!learning);
  }
</script>

<div class="learn">
  <span use:tooltip={{ text: t("audio.gate.learn_unavailable"), disabled: available || learning }}>
    <span class={["rings", learning && "listening"]} aria-hidden="true"></span>
    <Button
      size="lg"
      hue={learning ? "danger" : "purple"}
      icon={learning ? "stop" : "microphone"}
      disabled={!available && !learning}
      aria-pressed={learning}
      onclick={press}
    >
      {#if learning}
        <span class="label">{t("voice.gate.listening")}</span>
        <span class="mono timer">{seconds}</span>
      {:else}
        {t("audio.gate.learn_start")}
      {/if}
    </Button>
  </span>
  {#if floor !== null && !learning}
    <Chip hue="neutral" icon="waveform">
      <span class="mono">{t("voice.gate.floor", { value: floor.toFixed(DECIMALS) })}</span>
    </Chip>
  {/if}
  <p class="sr-only" role="status" aria-live="polite">{status}</p>
</div>

<style>
  .learn {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-3);
  }

  .learn > span:first-child {
    position: relative;
    display: inline-grid;
  }

  .label {
    white-space: nowrap;
  }

  .timer {
    min-width: 2ch;
    text-align: right;
  }

  /* Two rings that swell out of the button while it listens. */
  .rings {
    position: absolute;
    inset: 0;
    border-radius: var(--r-pill);
    pointer-events: none;
  }

  .rings::before,
  .rings::after {
    content: "";
    position: absolute;
    inset: 0;
    border-radius: inherit;
    box-shadow: 0 0 0 3px var(--danger);
    opacity: 0;
  }

  .listening::before,
  .listening::after {
    animation: learn-ring calc(var(--dur-loop) * 1.6) var(--ease-out) infinite;
  }

  .listening::after {
    animation-delay: calc(var(--dur-loop) * 0.8);
  }

  @keyframes learn-ring {
    from {
      opacity: 0.8;
      transform: scale(1);
    }
    to {
      opacity: 0;
      transform: scale(1.25, 1.7);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    :global(:root:not([data-motion="full"])) .listening::before,
    :global(:root:not([data-motion="full"])) .listening::after {
      animation: none;
      opacity: 0.6;
    }
  }

  :global(:root[data-motion="reduced"]) .listening::before,
  :global(:root[data-motion="reduced"]) .listening::after {
    animation: none;
    opacity: 0.6;
  }
</style>
