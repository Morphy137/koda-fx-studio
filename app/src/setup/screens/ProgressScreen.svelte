<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import { Button, Icon, ProgressBar, Spinner } from "$lib/ui";
  import { wizard } from "../wizard.svelte";
  import ScreenLayout from "./ScreenLayout.svelte";

  const steps = $derived(wizard.steps);
  // Once the job is over every step counts as done, the last one included.
  const current = $derived(wizard.completed ? steps.length : Math.max(0, steps.indexOf(wizard.progress.step)));
  const title = $derived(
    wizard.completed ? t("setup.progress.complete_title") : t(`setup.progress.${wizard.job}_title`),
  );
  const subtitle = $derived(
    wizard.completed
      ? t("setup.progress.complete_hint")
      : wizard.cancelling
        ? t("setup.progress.cancelling")
        : t("setup.progress.hint"),
  );
</script>

<svelte:window
  onpointerdown={() => wizard.holdCountdown()}
  onkeydown={(event) => {
    // Enter and Space press the focused Continue button; they must not stop it first.
    if (event.key !== "Enter" && event.key !== " ") wizard.holdCountdown();
  }}
  onwheel={() => wizard.holdCountdown()}
/>

<ScreenLayout {title} {subtitle}>
  <ProgressBar value={wizard.progress.fraction * 100} size="lg" showValue label={title} />
  <ol class="steps">
    {#each steps as step, index (step)}
      <li class:done={index < current} class:active={index === current}>
        <span class="dot">
          {#if index < current}
            <Icon name="check" size={14} />
          {:else if index === current}
            <Spinner size={14} />
          {/if}
        </span>
        {t(`setup.progress.step.${step}`)}
      </li>
    {/each}
  </ol>

  {#snippet actions()}
    {#if wizard.completed}
      {#if wizard.countdown !== null}
        <p class="note" aria-live="polite">{t("setup.progress.auto_continue", { seconds: wizard.countdown })}</p>
      {/if}
      <Button size="lg" icon="arrow-right" onclick={() => wizard.continueFromSummary()}>
        {t("setup.progress.continue")}
      </Button>
    {:else if wizard.job === "update" || wizard.job === "repair"}
      <p class="note">{t("setup.progress.update_no_cancel")}</p>
    {:else if wizard.job === "install"}
      <Button variant="ghost" hue="neutral" disabled={!wizard.cancellable} onclick={() => wizard.requestClose()}>
        {t("setup.progress.cancel")}
      </Button>
    {/if}
  {/snippet}
</ScreenLayout>

<style>
  .steps {
    display: grid;
    gap: var(--s-2);
    margin: var(--s-2) 0 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    align-items: center;
    gap: var(--s-3);
    color: var(--ink-faint);
    font-weight: 600;
    transition: color var(--dur-2) var(--ease-out);
  }

  li.done,
  li.active {
    color: var(--ink);
  }

  .dot {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    border-radius: var(--r-pill);
    border: 2px solid var(--line);
    background: var(--surface);
  }

  li.done .dot {
    border-color: var(--ok);
    background: var(--ok);
    color: var(--on-ok);
  }

  li.active .dot {
    border-color: var(--accent);
  }

  .note {
    margin: 0;
    color: var(--ink-soft);
    font-size: var(--fs-sm);
  }
</style>
