<script lang="ts">
  // The coach-mark tour: a spotlight around a real element of the current screen and a small
  // card with one line of explanation and, where it makes sense, a "try it" action. The page
  // stays usable underneath. Keyboard: arrows / Home / End move, Escape leaves, focus goes to
  // the card at every stop. Motion follows the reduced-motion setting.
  import { tick } from "svelte";
  import { chain, engine, soundboard } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Button, IconButton, motionReduced, portal } from "$lib/ui";
  import { LevelMeter } from "$lib/ui/audio";
  import { TOUR_STEPS, placeCard, tourKey } from "./tour.js";
  import { firstRun } from "./first-run.svelte";

  /** How long to wait for a stop's element after navigating, in ms. */
  const FIND_TIMEOUT_MS = 2000;
  const SPOT_PADDING = 8;

  type Rect = { top: number; left: number; width: number; height: number };

  const step = $derived(firstRun.tourStep);
  const index = $derived(firstRun.tourIndex ?? 0);
  const last = $derived(index === TOUR_STEPS.length - 1);

  let rect = $state<Rect | null>(null);
  let card: HTMLElement | undefined = $state();
  let tourRoot: HTMLElement | undefined = $state();
  let cardSize = $state({ width: 320, height: 180 });
  let viewport = $state({ width: 1200, height: 800 });
  let tried = $state(false);
  let target: Element | null = null;
  let frame = 0;

  const place = $derived(placeCard(rect, cardSize, viewport));
  const sounds = $derived(soundboard.sounds.filter((sound) => sound.state === "ready"));
  /** The "try it" already happened, or there is nothing left to do (the engine already runs). */
  const tryDone = $derived(tried || (step?.tryIt === "start_engine" && engine.running));

  function measure() {
    viewport = { width: window.innerWidth, height: window.innerHeight };
    if (!target || !target.isConnected) {
      rect = null;
      return;
    }
    const box = target.getBoundingClientRect();
    const next = {
      top: box.top - SPOT_PADDING,
      left: box.left - SPOT_PADDING,
      width: box.width + SPOT_PADDING * 2,
      height: box.height + SPOT_PADDING * 2,
    };
    // Live meters mutate the DOM every frame: only a real move re-renders the spotlight.
    if (rect && rect.top === next.top && rect.left === next.left && rect.width === next.width && rect.height === next.height) return;
    rect = next;
  }

  function scheduleMeasure() {
    // At most one pending frame; a steady stream of mutations cannot keep postponing it.
    if (frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      measure();
    });
  }

  async function findTarget(name: string): Promise<Element | null> {
    const started = performance.now();
    while (performance.now() - started < FIND_TIMEOUT_MS) {
      const found = document.querySelector(`[data-tour="${name}"]`);
      if (found) return found;
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
    return null;
  }

  // Every stop: find the element (the page may still be loading), bring it into view, focus the card.
  $effect(() => {
    const current = step;
    if (!current) return;
    tried = false;
    let cancelled = false;
    void (async () => {
      const found = await findTarget(current.target);
      if (cancelled) return;
      target = found;
      found?.scrollIntoView({ block: "center", behavior: motionReduced() ? "auto" : "smooth" });
      measure();
      await tick();
      card?.focus();
    })();
    return () => {
      cancelled = true;
    };
  });

  // Follow scrolling, resizing and layout changes while the tour runs.
  $effect(() => {
    if (!step) return;
    const resize = new ResizeObserver(scheduleMeasure);
    resize.observe(document.body);
    // Content can move the target without resizing the body (inner scroll areas, late data).
    const mutation = new MutationObserver((records) => {
      // The tour's own spotlight and card are ignored, or measuring would feed itself.
      if (records.some((record) => !tourRoot?.contains(record.target))) scheduleMeasure();
    });
    mutation.observe(document.body, { subtree: true, childList: true, attributes: true, characterData: true });
    // Capture phase: events of any element. Transitions and animations move boxes without mutations.
    const events = ["scroll", "transitionend", "animationend"];
    for (const name of events) window.addEventListener(name, scheduleMeasure, true);
    window.addEventListener("resize", scheduleMeasure);
    return () => {
      resize.disconnect();
      mutation.disconnect();
      for (const name of events) window.removeEventListener(name, scheduleMeasure, true);
      window.removeEventListener("resize", scheduleMeasure);
      cancelAnimationFrame(frame);
      frame = 0;
    };
  });

  $effect(() => {
    if (!card) return;
    const observer = new ResizeObserver(() => {
      if (card) cardSize = { width: card.offsetWidth, height: card.offsetHeight };
    });
    observer.observe(card);
    return () => observer.disconnect();
  });

  function onKeydown(event: KeyboardEvent) {
    if (!step) return;
    const command = tourKey(event);
    if (!command) return;
    // Arrows keep their meaning inside fields and sliders outside the card.
    const active = document.activeElement;
    const inCard = active instanceof Node && card?.contains(active);
    if (command !== "exit" && !inCard && active !== document.body) return;
    event.preventDefault();
    if (command === "exit") void firstRun.endTour();
    else if (command === "next") void firstRun.tourNext();
    else if (command === "prev") void firstRun.tourPrev();
    else if (command === "first") void firstRun.tourGo(0);
    else void firstRun.tourGo(TOUR_STEPS.length - 1);
  }

  async function tryIt() {
    switch (step?.tryIt) {
      case "start_engine":
      case "speak":
        if (!engine.running) await engine.start();
        break;
      case "monitor_fx":
        if (!engine.running) await engine.start();
        await chain.setFxEnabled(true);
        await engine.setMonitorEnabled(true);
        break;
      case "play_clip":
        if (sounds[0]) await soundboard.trigger(sounds[0].id);
        break;
    }
    tried = true;
  }
</script>

<svelte:window onkeydown={onKeydown} />

{#if step}
  <div class="tour" use:portal bind:this={tourRoot}>
    {#if rect}
      <div
        class="spot"
        aria-hidden="true"
        style="top: {rect.top}px; left: {rect.left}px; width: {rect.width}px; height: {rect.height}px;"
      ></div>
    {:else}
      <div class="dim" aria-hidden="true"></div>
    {/if}
    <div
      bind:this={card}
      class="card"
      role="dialog"
      aria-modal="false"
      aria-labelledby="tour-title"
      aria-describedby="tour-body"
      tabindex="-1"
      style="top: {place.top}px; left: {place.left}px;"
    >
      <header class="head">
        <span class="count">{t("setup.tour.progress", { current: index + 1, total: TOUR_STEPS.length })}</span>
        <IconButton icon="close" size="sm" variant="ghost" hue="neutral" label={t("setup.tour.skip")} onclick={() => void firstRun.endTour()} />
      </header>
      <h2 id="tour-title" class="display title">{t(`setup.tour.steps.${step.id}.title`)}</h2>
      <p id="tour-body" class="body">{t(`setup.tour.steps.${step.id}.body`)}</p>

      {#if step.tryIt}
        <div class="try">
          {#if step.tryIt === "play_clip" && sounds.length === 0}
            <span class="text-soft">{t("setup.tour.no_clip")}</span>
          {:else if tryDone}
            <span class="done">{t(`setup.tour.try_done.${step.tryIt}`)}</span>
          {:else}
            <Button size="sm" variant="soft" icon="bolt" onclick={() => void tryIt()}>{t(`setup.tour.try.${step.tryIt}`)}</Button>
          {/if}
          {#if step.tryIt === "speak"}
            <LevelMeter orientation="horizontal" style="--length: 100%" rmsDb={engine.inputRmsDb} peakDb={engine.inputPeakDb} active={engine.running} />
          {/if}
        </div>
      {/if}

      <div class="dots" aria-hidden="true">
        {#each TOUR_STEPS as item, position (item.id)}
          <span class={["d", position === index && "on"]}></span>
        {/each}
      </div>
      <footer class="foot">
        <Button size="sm" variant="ghost" hue="neutral" onclick={() => void firstRun.endTour()}>{t("setup.tour.skip")}</Button>
        <span class="spacer"></span>
        <Button size="sm" variant="soft" hue="neutral" disabled={index === 0} onclick={() => void firstRun.tourPrev()}>{t("setup.tour.prev")}</Button>
        <Button size="sm" iconEnd={last ? "check" : "arrow-right"} onclick={() => void firstRun.tourNext()}>
          {last ? t("setup.tour.finish") : t("setup.tour.next")}
        </Button>
      </footer>
    </div>
  </div>
{/if}

<style>
  .tour {
    position: fixed;
    inset: 0;
    z-index: 900;
    pointer-events: none;
  }

  .spot,
  .dim {
    position: fixed;
    border-radius: var(--r-lg);
    box-shadow: 0 0 0 9999px var(--scrim);
    outline: 3px solid var(--accent);
    outline-offset: 2px;
    transition:
      top var(--dur-3) var(--ease-out),
      left var(--dur-3) var(--ease-out),
      width var(--dur-3) var(--ease-out),
      height var(--dur-3) var(--ease-out);
  }

  .dim {
    inset: 0;
    border-radius: 0;
    outline: none;
    box-shadow: none;
    background: var(--scrim);
  }

  .card {
    position: fixed;
    display: grid;
    gap: var(--s-2);
    width: min(340px, calc(100vw - 24px));
    max-height: calc(100vh - 24px);
    overflow: auto;
    padding: var(--s-4);
    border-radius: var(--r-lg);
    background: var(--bg);
    color: var(--ink);
    box-shadow: 0 var(--lift-3) 0 var(--shadow-color);
    pointer-events: auto;
    outline: none;
    transition:
      top var(--dur-3) var(--ease-out),
      left var(--dur-3) var(--ease-out);
  }

  .card:focus-visible {
    outline: 3px solid var(--accent);
    outline-offset: 2px;
  }

  @media (prefers-reduced-motion: reduce) {
    .spot,
    .card {
      transition: none;
    }
  }

  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .count {
    color: var(--ink-soft);
    font-size: var(--fs-sm);
  }

  .title {
    font-size: var(--fs-xl);
  }

  .body {
    color: var(--ink-soft);
  }

  .try {
    display: grid;
    gap: var(--s-2);
    padding: var(--s-3);
    border-radius: var(--r-md);
    background: var(--surface);
  }

  .done {
    font-weight: 600;
  }

  .dots {
    display: flex;
    gap: 4px;
  }

  .d {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--surface-2);
  }

  .d.on {
    width: 16px;
    border-radius: 3px;
    background: var(--accent);
  }

  .foot {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-2);
  }

  .spacer {
    flex: 1;
  }
</style>
