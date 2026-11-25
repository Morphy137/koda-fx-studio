<script lang="ts">
  // Stage 1 of the wizard: what the PC has. One screen at a time, in the order things block:
  // VB-Cable (install, restart), then a microphone (waits for hot-plug), then a summary.
  import { t } from "$lib/i18n/index.svelte";
  import { Button, Callout, Icon, Spinner, confirmDialog } from "$lib/ui";
  import CableInstall from "./CableInstall.svelte";
  import Hero from "./Hero.svelte";
  import { canSkipRestart } from "./flow.js";
  import { firstRun } from "./first-run.svelte";

  const status = $derived(firstRun.status);
  const components = $derived(status?.components ?? null);
  const cableSkipped = $derived(firstRun.state?.cable === "skipped");
  let reinstall = $state(false);

  async function restartNow() {
    const confirmed = await confirmDialog({
      title: t("setup.cable.restart_confirm_title"),
      message: t("setup.cable.restart_confirm_body"),
      confirmLabel: t("setup.cable.restart_confirm"),
      cancelLabel: t("setup.cancel"),
    });
    if (confirmed) await firstRun.restartWindows();
  }
</script>

<div class="components" aria-live="polite">
  {#if firstRun.screen === "checking"}
    <div class="center">
      <Spinner size={32} label={t("setup.checking")} />
      <p class="text-soft">{t("setup.checking")}</p>
    </div>
  {:else if firstRun.screen === "cable_missing" || (firstRun.screen === "cable_stale" && reinstall)}
    <CableInstall />
  {:else if firstRun.screen === "cable_reboot"}
    <Hero icon="refresh" hue="warn" title={t("setup.cable.reboot_title")} body={t("setup.cable.reboot_body")}>
      <Button icon="refresh" loading={firstRun.busy} onclick={() => void restartNow()}>{t("setup.cable.restart_now")}</Button>
      <Button variant="soft" hue="neutral" icon="clock" onclick={() => firstRun.later()}>{t("setup.cable.restart_later")}</Button>
    </Hero>
    {#if canSkipRestart(status)}
      <div class="aside">
        <Button variant="ghost" hue="neutral" size="sm" onclick={() => void firstRun.continueWithoutRestart()}>{t("setup.cable.continue_anyway")}</Button>
      </div>
    {/if}
  {:else if firstRun.screen === "cable_stale"}
    <Hero icon="warning" hue="danger" title={t("setup.cable.stale_title")} body={t("setup.cable.stale_body")}>
      <Button icon="refresh" onclick={() => void firstRun.refresh()}>{t("setup.components.check_again")}</Button>
      <Button variant="soft" hue="neutral" icon="import" onclick={() => (reinstall = true)}>{t("setup.cable.reinstall")}</Button>
      <Button variant="ghost" hue="neutral" onclick={() => void firstRun.skipCable()}>{t("setup.cable.skip")}</Button>
    </Hero>
  {:else if firstRun.screen === "no_mic"}
    <Hero icon="microphone" hue="orange" title={t("setup.components.no_mic_title")} body={t("setup.components.no_mic_body")} pulse>
      <span class="waiting"><Spinner size={16} />{t("setup.components.no_mic_waiting")}</span>
      <Button variant="soft" hue="neutral" icon="refresh" onclick={() => void firstRun.refresh()}>{t("setup.components.check_again")}</Button>
    </Hero>
  {:else if components}
    <Hero icon="check" hue="ok" title={t("setup.components.ready_title")} body={t("setup.components.ready_body")}>
      <Button iconEnd="arrow-right" onclick={() => void firstRun.continueToQuickSetup()}>{t("setup.continue")}</Button>
    </Hero>
    <ul class="checklist">
      <li class={cableSkipped ? "warn" : "ok"}>
        <Icon name={cableSkipped ? "warning" : "check"} size={18} />
        {t(cableSkipped ? "setup.components.cable_skipped" : "setup.components.cable_ok")}
        {#if cableSkipped}
          <Button variant="ghost" size="sm" onclick={() => void firstRun.unskipCable()}>{t("setup.cable.install")}</Button>
        {/if}
      </li>
      <li class="ok">
        <Icon name="check" size={18} />
        {t("setup.components.mic_ok", { count: components.microphones })}
      </li>
      {#if components.k688}
        <li class="ok"><Icon name="star" size={18} />{t("setup.components.k688")}</li>
      {/if}
      <li class={components.outputs > 0 ? "ok" : "warn"}>
        <Icon name={components.outputs > 0 ? "headphones" : "warning"} size={18} />
        {t(components.outputs > 0 ? "setup.components.output_ok" : "setup.components.output_missing")}
      </li>
    </ul>
    {#if cableSkipped}
      <Callout variant="info" icon="info">{t("setup.cable.skip_body")}</Callout>
    {/if}
  {/if}
</div>

<style>
  /* Centred in the wizard's body; taller content scrolls from the top. */
  .components {
    display: grid;
    flex: 1 0 auto;
    align-content: safe center;
    gap: var(--s-4);
  }

  .aside {
    display: flex;
    justify-content: flex-end;
  }

  .center {
    display: grid;
    justify-items: center;
    gap: var(--s-3);
    padding: var(--s-7) 0;
  }

  .waiting {
    display: inline-flex;
    align-items: center;
    gap: var(--s-2);
    color: var(--ink-soft);
  }

  .checklist {
    display: grid;
    gap: var(--s-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .checklist li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-2);
    padding: var(--s-2) var(--s-3);
    border-radius: var(--r-md);
    background: var(--surface);
  }

  .checklist li.ok :global(svg) {
    color: var(--ok-deep);
  }

  .checklist li.warn :global(svg) {
    color: var(--warn-deep);
  }
</style>
