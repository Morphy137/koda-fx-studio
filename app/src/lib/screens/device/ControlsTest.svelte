<script lang="ts">
  // A guided, read-only check of the microphone: speak (and, on a model that reports its own mute,
  // tap it) while the app confirms what it observes on the live meters.
  import { untrack } from "svelte";
  import { engine } from "$lib/audio";
  import { advanceProgress, initialProgress, isComplete, type ControlsProgress } from "$lib/audio/device-info";
  import { t } from "$lib/i18n/index.svelte";
  import { Button, Icon } from "$lib/ui";
  import DeviceSection from "./DeviceSection.svelte";

  interface Step {
    key: string;
    label: string;
    hint: string;
    done: boolean;
    /** Replaces the hint while the step is half-way (the mute is on, waiting for the unmute). */
    midway?: string;
  }

  let active = $state(false);
  let progress = $state<ControlsProgress>(initialProgress());

  const reportsTouchMute = $derived(engine.micProfile === "fifine_k688");
  const complete = $derived(isComplete(progress, reportsTouchMute));
  const started = $derived(progress.signal || progress.level || progress.touchMute !== "idle");

  $effect(() => {
    const sample = { peakDb: engine.inputPeakDb, hardwareMuted: engine.hardwareMuted };
    if (!active) return;
    untrack(() => {
      progress = advanceProgress(progress, sample, reportsTouchMute);
    });
  });

  // The test only makes sense while the engine runs.
  $effect(() => {
    if (!engine.isRunning) active = false;
  });

  const steps = $derived.by((): Step[] => {
    const list: Step[] = [
      { key: "signal", label: t("device.tests.signal"), hint: t("device.tests.signal_hint"), done: progress.signal },
      { key: "level", label: t("device.tests.level"), hint: t("device.tests.level_hint"), done: progress.level },
    ];
    if (reportsTouchMute) {
      list.push({
        key: "touch",
        label: t("device.tests.touch"),
        hint: t("device.tests.touch_hint"),
        done: progress.touchMute === "done",
        midway: progress.touchMute === "muted" ? t("device.tests.touch_muted") : undefined,
      });
    }
    return list;
  });

  const summary = $derived.by((): string => {
    if (complete) return t("device.tests.passed_all");
    if (active) return t("device.tests.summary_running");
    if (!started) return t("device.tests.summary_idle");
    return t("device.tests.summary_partial", { done: steps.filter((step) => step.done).length, total: steps.length });
  });

  function start() {
    progress = initialProgress();
    active = true;
  }

  function hintOf(step: Step): string {
    if (step.done) return t("device.tests.passed");
    return step.midway ?? step.hint;
  }
</script>

<DeviceSection id="tests" icon="check" title={t("device.tests.title")} {summary}>
  <p class="intro">{t("device.tests.intro")}</p>

  <ul class="steps" role="list" aria-live="polite">
    {#each steps as step (step.key)}
      <li class={["step", step.done && "done"]}>
        <span class="mark" aria-hidden="true"><Icon name={step.done ? "check" : "clock"} size={18} /></span>
        <span class="text">
          <span class="label">{step.label}</span>
          <span class="hint">{hintOf(step)}</span>
        </span>
      </li>
    {/each}
  </ul>

  <div class="actions">
    {#if active}
      <Button variant="soft" icon="stop" onclick={() => (active = false)}>{t("device.tests.stop")}</Button>
    {:else}
      <Button icon={started ? "refresh" : "play"} disabled={!engine.isRunning} onclick={start}>
        {started ? t("device.tests.restart") : t("device.tests.start")}
      </Button>
    {/if}
    {#if !engine.isRunning}
      <span class="needs">{t("device.tests.needs_engine")}</span>
    {/if}
  </div>
</DeviceSection>

<style>
  .intro {
    margin: 0 0 var(--s-3);
    color: var(--ink-soft);
    font-size: var(--fs-sm);
  }

  .steps {
    display: grid;
    gap: var(--s-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .step {
    display: flex;
    align-items: center;
    gap: var(--s-3);
    padding: var(--s-2) var(--s-3);
    border-radius: var(--r-md);
    background: var(--surface-2);
  }

  .mark {
    display: grid;
    flex: none;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: 50%;
    background: var(--sunken-2);
    color: var(--ink-soft);
    transition:
      background-color var(--dur-3) var(--ease-out),
      color var(--dur-3) var(--ease-out);
  }

  .done .mark {
    background: var(--ok);
    color: var(--on-ok);
  }

  .text {
    display: grid;
    gap: 2px;
    min-width: 0;
  }

  .label {
    font-size: var(--fs-sm);
    font-weight: 600;
  }

  .hint {
    color: var(--ink-soft);
    font-size: var(--fs-xs);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-3);
    margin-top: var(--s-4);
  }

  .needs {
    color: var(--ink-soft);
    font-size: var(--fs-sm);
  }
</style>
