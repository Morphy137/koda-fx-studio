<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import { Button, Checkbox, Toggle } from "$lib/ui";
  import { errorMessage } from "../messages";
  import { wizard } from "../wizard.svelte";
  import ScreenLayout from "./ScreenLayout.svelte";

  const isDefault = $derived(wizard.folder === wizard.info?.default_folder);
</script>

<ScreenLayout title={t("setup.options.title")} subtitle={t("setup.options.subtitle")}>
  <div class="field">
    <span class="eyebrow">{t("setup.options.folder")}</span>
    <div class="folder-row">
      <code class="folder" class:invalid={wizard.folderError} title={wizard.folder}>{wizard.folder}</code>
      <Button size="sm" variant="soft" hue="neutral" icon="folder-open" onclick={() => void wizard.pickFolder()}>
        {t("setup.options.change")}
      </Button>
      {#if !isDefault}
        <Button size="sm" variant="ghost" hue="neutral" onclick={() => wizard.resetFolder()}>
          {t("setup.options.reset")}
        </Button>
      {/if}
    </div>
    {#if wizard.folderError}
      <p class="error" role="alert">{errorMessage(wizard.folderError)}</p>
    {/if}
  </div>

  <div class="choice">
    <Checkbox bind:checked={wizard.desktopShortcut} label={t("setup.options.desktop")} />
    <p class="hint">{t("setup.options.desktop_hint")}</p>
  </div>

  <div class="choice">
    <Toggle bind:checked={wizard.launchAtLogin} label={t("setup.options.autostart")} />
    <p class="hint">{t("setup.options.autostart_hint")}</p>
  </div>

  {#snippet actions()}
    <Button variant="ghost" hue="neutral" icon="arrow-left" onclick={() => wizard.go("welcome")}>
      {t("setup.options.back")}
    </Button>
    <Button size="lg" icon="check" loading={wizard.busy} onclick={() => void wizard.installFresh()}>
      {t("setup.options.install")}
    </Button>
  {/snippet}
</ScreenLayout>

<style>
  .field {
    display: grid;
    gap: var(--s-2);
  }

  .folder-row {
    display: flex;
    align-items: center;
    gap: var(--s-2);
  }

  .folder {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    padding: var(--s-2) var(--s-3);
    border: 2px solid var(--line);
    border-radius: var(--r-sm);
    background: var(--surface);
    font-family: var(--font-mono);
    font-size: var(--fs-sm);
    user-select: text;
  }

  .folder.invalid {
    border-color: var(--danger);
  }

  .error {
    margin: 0;
    color: var(--danger);
    font-size: var(--fs-sm);
  }

  .choice {
    display: grid;
    gap: var(--s-1);
  }

  .hint {
    margin: 0 0 0 var(--s-7);
    color: var(--ink-soft);
    font-size: var(--fs-sm);
  }
</style>
