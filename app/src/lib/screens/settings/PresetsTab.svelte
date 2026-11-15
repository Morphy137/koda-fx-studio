<script lang="ts">
  // Preset management: the user's presets as rows with rename, overwrite, export and delete, plus
  // import and "save current as…". The operations are the ones Home's context menu uses.
  import { chain, presetEntryLabel, presets } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Button, EmptyState, Icon, IconButton, Panel, hueStyle, staggerIn } from "$lib/ui";
  import { deletePreset, exportPreset, importPreset, overwritePreset } from "$lib/screens/presets/preset-actions";
  import { presetDialog } from "$lib/screens/presets/preset-dialog.svelte";
  import { presetVisual } from "$lib/screens/presets/preset-visuals";

  const ICON_SIZE = 22;
</script>

<div class="tab">
  <div class="toolbar">
    <Button icon="plus" onclick={() => presetDialog.openSave()}>{t("home.presets.save_tile")}</Button>
    <Button icon="import" variant="soft" hue="neutral" onclick={() => void importPreset()}>{t("presets.import")}</Button>
  </div>

  {#if presets.user.length === 0}
    <Panel padding="lg">
      <EmptyState icon="save" hue="blue" title={t("settings.presets.empty_title")} description={t("settings.presets.empty_hint")} />
    </Panel>
  {:else}
    <ul class="rows" role="list">
      {#each presets.user as entry, index (entry.id)}
        {@const visual = presetVisual(entry, index)}
        {@const label = presetEntryLabel(entry)}
        <li use:staggerIn={{ index }}>
          <Panel padding="md">
            <div class="row">
              <span class="block" style={hueStyle(visual.hue)} aria-hidden="true"><Icon name={visual.icon} size={ICON_SIZE} /></span>
              <span class="name display">{label}</span>
              {#if chain.preset === entry.id}
                <span class="active display-sm">{t("settings.presets.active")}</span>
              {/if}
              <span class="actions">
                <IconButton icon="pencil" label={t("presets.rename")} variant="ghost" size="sm" onclick={() => presetDialog.openRename(entry)} />
                <IconButton icon="save" label={t("presets.overwrite")} variant="ghost" size="sm" onclick={() => void overwritePreset(entry)} />
                <IconButton icon="export" label={t("presets.export")} variant="ghost" size="sm" onclick={() => void exportPreset(entry)} />
                <IconButton icon="trash" label={t("presets.delete")} variant="ghost" size="sm" hue="danger" onclick={() => void deletePreset(entry)} />
              </span>
            </div>
          </Panel>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .tab {
    display: grid;
    gap: var(--s-4);
    max-width: 720px;
  }

  .toolbar {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s-3);
  }

  .rows {
    display: grid;
    gap: var(--s-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .row {
    display: flex;
    align-items: center;
    gap: var(--s-3);
  }

  .block {
    display: grid;
    flex: none;
    place-items: center;
    width: 40px;
    height: 40px;
    border-radius: var(--r-md);
    background: var(--c);
    color: var(--on-c);
    box-shadow: 0 var(--lift-2) 0 var(--c-deep);
  }

  .name {
    flex: 1;
    min-width: 0;
    padding-top: 0.3em;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--fs-lg);
  }

  .active {
    padding: 3px var(--s-3);
    border-radius: var(--r-pill);
    background: var(--ok);
    color: var(--on-ok);
  }

  .actions {
    display: inline-flex;
    gap: var(--s-1);
  }
</style>
