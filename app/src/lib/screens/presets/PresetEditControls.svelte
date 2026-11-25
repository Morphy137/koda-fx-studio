<script lang="ts">
  // What to do with the edits of the active preset: save them over it, go back to its saved sound,
  // or keep them as a new preset. Renders nothing while the preset is unmodified. The compact form
  // (icon buttons) fits the Voice header; the full one sits in the Home shelf's header, next to its
  // overflow button (the parent lays the group out).
  import { chain, presetEntryLabel, presets } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Button, Chip, Icon, IconButton, tooltip } from "$lib/ui";
  import { revertActivePreset, saveActivePreset } from "./preset-actions";
  import { presetDialog } from "./preset-dialog.svelte";

  let { compact = false }: { compact?: boolean } = $props();

  const activeEntry = $derived(chain.preset ? presets.find(chain.preset) : undefined);
  const activeName = $derived(activeEntry ? presetEntryLabel(activeEntry) : "");
</script>

{#if chain.preset !== null && chain.presetModified}
  {#if compact}
    <span
      class="dot"
      role="img"
      aria-label={t("presets.modified")}
      use:tooltip={t("presets.modified_hint", { name: activeName })}
    >
      <Icon name="pencil" size={16} />
    </span>
    <IconButton icon="save" variant="soft" hue="accent" label={t("presets.save_changes")} onclick={() => void saveActivePreset()} />
    <IconButton icon="refresh" variant="soft" hue="neutral" label={t("presets.revert")} onclick={() => void revertActivePreset()} />
  {:else}
    <span use:tooltip={t("presets.modified_hint", { name: activeName })}>
      <Chip hue="accent" icon="pencil">{t("presets.modified")}</Chip>
    </span>
    <Button size="sm" icon="save" onclick={() => void saveActivePreset()}>{t("presets.save_changes")}</Button>
    <Button size="sm" variant="soft" hue="neutral" icon="refresh" onclick={() => void revertActivePreset()}>
      {t("presets.revert")}
    </Button>
    <Button size="sm" variant="soft" hue="neutral" icon="plus" onclick={() => presetDialog.openSave()}>
      {t("presets.save_as_new")}
    </Button>
  {/if}
{/if}

<style>
  .dot {
    display: inline-grid;
    flex: none;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: var(--r-pill);
    background: var(--accent);
    color: var(--on-accent);
  }
</style>
