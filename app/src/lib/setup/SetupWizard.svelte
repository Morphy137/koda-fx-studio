<script lang="ts">
  // The first-run wizard: a large dialog with the stage strip on top, the components check or
  // the quick setup in the body, and "later" / "skip setup" in the footer. It never closes on a
  // stray Escape or click outside: leaving is always an explicit choice that is persisted.
  import { t } from "$lib/i18n/index.svelte";
  import { Button, Icon, Modal, confirmDialog } from "$lib/ui";
  import ComponentsStep from "./ComponentsStep.svelte";
  import QuickSetup from "./QuickSetup.svelte";
  import { firstRun } from "./first-run.svelte";

  const STAGES = ["components", "quick_setup", "tour"] as const;

  const stage = $derived(firstRun.state?.stage ?? "components");
  const stageIndex = $derived(Math.max(0, STAGES.indexOf(stage as (typeof STAGES)[number])));
  const installing = $derived(firstRun.install.phase === "installing");

  async function skipAll() {
    const confirmed = await confirmDialog({
      title: t("setup.skip_all_title"),
      message: t("setup.skip_all_body"),
      confirmLabel: t("setup.skip_all_confirm"),
      cancelLabel: t("setup.cancel"),
    });
    if (confirmed) await firstRun.skipAll();
  }
</script>

<Modal
  open={firstRun.wizardOpen}
  size="lg"
  height="min(720px, 100%)"
  label={t("setup.title")}
  dismissible={false}
  bodyPadding="none"
>
  {#snippet header()}
    <div class="head">
      <span class="mark" aria-hidden="true"><Icon name="microphone" size={22} /></span>
      <h2 class="display title">{t("setup.title")}</h2>
      <ol class="stages" aria-label={t("setup.progress_label")}>
        {#each STAGES as id, index (id)}
          <li class={["stage", index < stageIndex && "done", index === stageIndex && "current"]} aria-current={index === stageIndex ? "step" : undefined}>
            <span class="dot" aria-hidden="true">
              {#if index < stageIndex}<Icon name="check" size={12} />{:else}{index + 1}{/if}
            </span>
            <span class="stage-label">{t(`setup.stages.${id}`)}</span>
          </li>
        {/each}
      </ol>
    </div>
  {/snippet}

  <div class="body">
    {#if stage === "components"}
      <ComponentsStep />
    {:else}
      <QuickSetup />
    {/if}
  </div>

  {#snippet footer()}
    <div class="foot">
      <Button variant="ghost" hue="neutral" size="sm" disabled={installing} onclick={() => void skipAll()}>{t("setup.skip_all")}</Button>
      <Button variant="soft" hue="neutral" size="sm" icon="clock" disabled={installing} onclick={() => firstRun.later()}>{t("setup.later")}</Button>
    </div>
  {/snippet}
</Modal>

<style>
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-3);
    width: 100%;
  }

  .mark {
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    border-radius: var(--r-md);
    background: var(--accent);
    color: var(--on-accent);
    box-shadow: 0 var(--lift-2) 0 var(--accent-deep);
    transform: rotate(-6deg);
  }

  .title {
    flex: 1 1 auto;
    font-size: var(--fs-xl);
  }

  .stages {
    display: flex;
    gap: var(--s-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .stage {
    display: inline-flex;
    align-items: center;
    gap: var(--s-1);
    color: var(--ink-soft);
    font-size: var(--fs-sm);
  }

  .dot {
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    border-radius: var(--r-pill);
    background: var(--surface-2);
    font-weight: 700;
    font-size: var(--fs-xs);
  }

  .stage.current {
    color: var(--ink);
    font-weight: 600;
  }

  .stage.current .dot {
    background: var(--accent);
    color: var(--on-accent);
  }

  .stage.done .dot {
    background: var(--ok);
    color: var(--on-accent);
  }

  /* Fills the dialog between header and footer; steps centre themselves in it. The quick setup
     scrolls its own step (its tabs and back / next row stay in view), the check scrolls here. */
  .body {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
    overflow-y: auto;
    padding: var(--s-5);
  }

  .foot {
    display: flex;
    justify-content: space-between;
    width: 100%;
    gap: var(--s-3);
  }

  @media (max-width: 640px) {
    .stage-label {
      display: none;
    }

    .body {
      padding: var(--s-4);
    }
  }
</style>
