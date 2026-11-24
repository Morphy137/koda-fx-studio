<script lang="ts">
  // Stage 2 of the wizard: microphone, room, starting sound and Discord, one step at a time
  // with back / next. The step is persisted as soon as it is reached.
  import { t } from "$lib/i18n/index.svelte";
  import { Button } from "$lib/ui";
  import DiscordStep from "./DiscordStep.svelte";
  import MicStep from "./MicStep.svelte";
  import NoiseStep from "./NoiseStep.svelte";
  import PresetStep from "./PresetStep.svelte";
  import { QUICK_STEPS } from "./flow.js";
  import { firstRun } from "./first-run.svelte";

  const step = $derived(firstRun.state?.quick_step ?? "mic");
  const index = $derived(QUICK_STEPS.indexOf(step));
  const last = $derived(index === QUICK_STEPS.length - 1);
</script>

<div class="quick">
  <nav class="steps" aria-label={t("setup.stages.quick_setup")}>
    {#each QUICK_STEPS as id, position (id)}
      <button
        type="button"
        class={["step", position === index && "current", position < index && "done"]}
        aria-current={position === index ? "step" : undefined}
        onclick={() => void firstRun.goToQuickStep(id)}
      >
        <span class="num">{position + 1}</span>{t(`setup.quick.steps.${id}`)}
      </button>
    {/each}
  </nav>
  <p class="sr-only" aria-live="polite">{t("setup.quick.step_of", { current: index + 1, total: QUICK_STEPS.length })}</p>

  <div class="content">
    {#key step}
      {#if step === "mic"}
        <MicStep />
      {:else if step === "noise"}
        <NoiseStep />
      {:else if step === "preset"}
        <PresetStep />
      {:else}
        <DiscordStep />
      {/if}
    {/key}
  </div>

  <div class="nav">
    <Button variant="soft" hue="neutral" icon="arrow-left" disabled={index === 0} onclick={() => void firstRun.prevQuickStep()}>{t("setup.back")}</Button>
    <Button iconEnd={last ? "check" : "arrow-right"} onclick={() => void firstRun.nextQuickStep()}>
      {last ? t("setup.quick.finish") : t("setup.next")}
    </Button>
  </div>
</div>

<style>
  .quick {
    display: grid;
    gap: var(--s-5);
  }

  .steps {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s-2);
  }

  .step {
    display: inline-flex;
    align-items: center;
    gap: var(--s-2);
    padding: var(--s-1) var(--s-3) var(--s-1) var(--s-1);
    border: 0;
    border-radius: var(--r-pill);
    background: var(--surface);
    color: var(--ink-soft);
    font: inherit;
    font-size: var(--fs-sm);
    cursor: pointer;
  }

  .num {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    border-radius: var(--r-pill);
    background: var(--surface-2);
    font-weight: 700;
  }

  .step.current {
    background: var(--accent);
    color: var(--on-accent);
    font-weight: 600;
  }

  .step.current .num {
    background: var(--on-accent);
    color: var(--accent-deep);
  }

  .step.done .num {
    background: var(--ok);
    color: var(--on-accent);
  }

  .content {
    min-height: 300px;
  }

  .nav {
    display: flex;
    justify-content: space-between;
    gap: var(--s-3);
  }
</style>
