<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import { Button, Icon, ProgressBar, Spinner } from "$lib/ui";
  import type { Step } from "../api";
  import { wizard } from "../wizard.svelte";
  import ScreenLayout from "./ScreenLayout.svelte";

  const INSTALL_STEPS: Step[] = ["prepare", "unpack", "copy", "shortcuts", "finish"];
  const UNINSTALL_STEPS: Step[] = ["prepare", "remove", "cleanup", "finish"];

  const steps = $derived(wizard.job === "uninstall" ? UNINSTALL_STEPS : INSTALL_STEPS);
  const current = $derived(Math.max(0, steps.indexOf(wizard.progress.step)));
  const title = $derived(t(`setup.progress.${wizard.job}_title`));
</script>

<ScreenLayout {title} subtitle={wizard.cancelling ? t("setup.progress.cancelling") : t("setup.progress.hint")}>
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
    {#if wizard.job === "update" || wizard.job === "repair"}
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
    color: #fff;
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
