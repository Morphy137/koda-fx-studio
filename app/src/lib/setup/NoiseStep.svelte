<script lang="ts">
  // Quick setup, room: a few quiet seconds measured through the noise gate's own "learn
  // silence" (which also sets the gate threshold) while the input level is sampled; the result
  // picks gate and denoiser settings. They are kept for the preset step.
  import { onDestroy } from "svelte";
  import { chain, engine } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Button, Callout, ProgressBar } from "$lib/ui";
  import { LevelMeter } from "$lib/ui/audio";
  import Hero from "./Hero.svelte";
  import { noiseFloor, noiseSuggestion } from "./flow.js";
  import { firstRun } from "./first-run.svelte";

  const MEASURE_SECONDS = 4;
  const SAMPLE_MS = 50;
  /** Time the gate needs to publish the learned threshold after learning stops. */
  const SETTLE_MS = 400;
  const GATE_THRESHOLD_ID = "gate.threshold_db";

  let measuring = $state(false);
  let progress = $state(0);
  let learnedThreshold = $state<number | null>(null);
  let applied = $state(false);
  let timer: ReturnType<typeof setInterval> | undefined;

  const floor = $derived(firstRun.state?.noise_floor_db ?? null);
  const suggestion = $derived(noiseSuggestion(floor, learnedThreshold));

  async function measure() {
    if (!engine.running || measuring) return;
    measuring = true;
    applied = false;
    progress = 0;
    const samples: number[] = [];
    // The gate learns only while it is on.
    chain.setModuleEnabled("gate", true);
    await chain.gateLearn(true);
    const started = performance.now();
    await new Promise<void>((resolve) => {
      timer = setInterval(() => {
        samples.push(engine.inputRmsDb);
        progress = Math.min(1, (performance.now() - started) / (MEASURE_SECONDS * 1000));
        if (progress >= 1) {
          clearInterval(timer);
          resolve();
        }
      }, SAMPLE_MS);
    });
    await chain.gateLearn(false);
    await new Promise((resolve) => setTimeout(resolve, SETTLE_MS));
    await chain.refresh();
    const threshold = chain.values[GATE_THRESHOLD_ID];
    learnedThreshold = typeof threshold === "number" ? threshold : null;
    const learnedFloor = engine.meters?.gate?.learned_floor_db ?? null;
    const measured = learnedFloor ?? noiseFloor(samples);
    if (measured !== null) await firstRun.saveNoiseFloor(Math.round(measured * 10) / 10);
    measuring = false;
  }

  function apply() {
    if (!suggestion) return;
    for (const [id, value] of Object.entries(suggestion.params)) chain.setParamById(id, value);
    applied = true;
  }

  onDestroy(() => {
    clearInterval(timer);
    if (measuring) void chain.gateLearn(false);
  });
</script>

<div class="noise">
  <Hero icon="denoise" hue="purple" title={t("setup.noise.title")} body={t("setup.noise.body", { seconds: MEASURE_SECONDS })}>
    {#if engine.running}
      <Button icon="record" loading={measuring} disabled={measuring} onclick={() => void measure()}>
        {floor === null ? t("setup.noise.start") : t("setup.noise.again")}
      </Button>
    {:else}
      <Button icon="power" loading={engine.busy} onclick={() => void engine.start()}>{t("setup.mic.start_engine")}</Button>
    {/if}
  </Hero>

  {#if !engine.running}
    <Callout variant="info" icon="info">{t("setup.noise.needs_engine")}</Callout>
  {/if}

  {#if measuring}
    <div class="measuring" aria-live="polite">
      <span class="display">{t("setup.noise.measuring")}</span>
      <ProgressBar value={progress} max={1} hue="purple" label={t("setup.noise.measuring")} />
      <LevelMeter orientation="horizontal" style="--length: 100%" rmsDb={engine.inputRmsDb} peakDb={engine.inputPeakDb} active />
    </div>
  {:else if suggestion && floor !== null}
    <div class={["result", suggestion.level]} aria-live="polite">
      <h4 class="display">{t(`setup.noise.result.${suggestion.level}.title`)}</h4>
      <p>{t(`setup.noise.result.${suggestion.level}.body`)}</p>
      <p class="mono floor">{t("setup.noise.floor", { value: floor.toFixed(1) })}</p>
      {#if applied}
        <Callout variant="ok" icon="check">{t("setup.noise.applied")}</Callout>
      {:else}
        <div><Button icon="check" onclick={apply}>{t("setup.noise.apply")}</Button></div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .noise {
    display: grid;
    gap: var(--s-4);
  }

  .measuring,
  .result {
    display: grid;
    gap: var(--s-3);
    padding: var(--s-4);
    border-radius: var(--r-lg);
    background: var(--surface);
  }

  .result.quiet {
    box-shadow: inset 4px 0 0 var(--ok);
  }

  .result.moderate {
    box-shadow: inset 4px 0 0 var(--warn);
  }

  .result.noisy {
    box-shadow: inset 4px 0 0 var(--danger);
  }

  .floor {
    color: var(--ink-soft);
    font-size: var(--fs-sm);
  }
</style>
