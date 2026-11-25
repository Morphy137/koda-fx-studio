<script lang="ts">
  // The wizard's three questions: Koda FX is open, installing an older version, stopping the
  // install. A small in-window overlay: the setup has a single fixed-size window.
  import { t } from "$lib/i18n/index.svelte";
  import { Button, Icon, type IconName } from "$lib/ui";
  import { wizard } from "./wizard.svelte";

  const installed = $derived(wizard.info?.installed?.version ?? "?");
  const version = $derived(wizard.info?.version ?? "");

  const ICONS: Record<string, IconName> = {
    running: "power",
    downgrade: "warning",
    confirm_quit: "stop",
  };

  function onkeydown(event: KeyboardEvent): void {
    if (event.key !== "Escape" || !wizard.dialog || wizard.closingApp) return;
    if (wizard.dialog === "confirm_quit") wizard.dialog = null;
    else wizard.dismissDialog();
  }
</script>

<svelte:window {onkeydown} />

{#if wizard.dialog}
  <div class="scrim">
    <div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="dialog-title">
      <span class="badge"><Icon name={ICONS[wizard.dialog]} size={24} /></span>
      {#if wizard.dialog === "running"}
        <h2 id="dialog-title" class="display">{t("setup.running.title")}</h2>
        <p>{wizard.stubborn ? t("setup.running.stubborn") : t("setup.running.body")}</p>
        <div class="actions">
          <Button variant="ghost" hue="neutral" disabled={wizard.closingApp} onclick={() => wizard.dismissDialog()}>
            {t("setup.running.cancel")}
          </Button>
          {#if wizard.stubborn}
            <Button variant="soft" hue="neutral" disabled={wizard.closingApp} onclick={() => void wizard.retryClosed()}>
              {t("setup.running.retry")}
            </Button>
            <Button hue="danger" loading={wizard.closingApp} onclick={() => void wizard.closeApp(true)}>
              {t("setup.running.force")}
            </Button>
          {:else}
            <Button loading={wizard.closingApp} onclick={() => void wizard.closeApp(false)}>
              {t("setup.running.close_app")}
            </Button>
          {/if}
        </div>
      {:else if wizard.dialog === "downgrade"}
        <h2 id="dialog-title" class="display">{t("setup.downgrade.title")}</h2>
        <p>{t("setup.downgrade.body", { installed, version })}</p>
        <div class="actions">
          <Button variant="ghost" hue="neutral" onclick={() => wizard.dismissDialog()}>
            {t("setup.downgrade.cancel", { installed })}
          </Button>
          <Button hue="warn" onclick={() => wizard.confirmDowngrade()}>{t("setup.downgrade.confirm", { version })}</Button>
        </div>
      {:else if wizard.dialog === "confirm_quit"}
        <h2 id="dialog-title" class="display">{t("setup.confirm_quit.title")}</h2>
        <p>{t("setup.confirm_quit.body")}</p>
        <div class="actions">
          <Button variant="ghost" hue="neutral" onclick={() => (wizard.dialog = null)}>
            {t("setup.confirm_quit.continue")}
          </Button>
          <Button hue="danger" onclick={() => void wizard.confirmCancel()}>{t("setup.confirm_quit.stop")}</Button>
        </div>
      {/if}
    </div>
  </div>
{/if}

<style>
  .scrim {
    position: fixed;
    inset: 44px 0 0;
    display: grid;
    place-items: center;
    background: color-mix(in srgb, var(--sunken) 45%, transparent);
    animation: fade var(--dur-2, 160ms) var(--ease-out, ease-out);
  }

  .dialog {
    display: grid;
    gap: var(--s-3);
    width: min(460px, calc(100% - 64px));
    padding: var(--s-5);
    border: 2px solid var(--line);
    border-radius: var(--r-xl);
    background: var(--bg);
    box-shadow: 0 var(--lift-3) 0 var(--shadow-color);
    animation: pop var(--dur-3, 220ms) var(--ease-spring, ease-out);
  }

  .badge {
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border-radius: var(--r-md);
    background: var(--accent);
    color: var(--on-accent);
  }

  h2,
  p {
    margin: 0;
  }

  p {
    color: var(--ink-soft);
    line-height: 1.45;
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--s-2);
    margin-top: var(--s-2);
  }

  @keyframes fade {
    from {
      opacity: 0;
    }
  }

  @keyframes pop {
    from {
      opacity: 0;
      transform: scale(0.94) translateY(8px);
    }
  }
</style>
