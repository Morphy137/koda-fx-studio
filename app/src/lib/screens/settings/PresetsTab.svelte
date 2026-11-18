<script lang="ts">
  // Preset management: every preset as the same compact card the Home shelf shows, with the same
  // context menu (apply, edit appearance, rename, overwrite, export, delete), plus import,
  // "save current as…" and "restore factory presets".
  import { chain, preferences, presetHint, presets, type PresetEntry } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { presetLook } from "$lib/screens/cards/card-appearance";
  import { favouritesFirst } from "$lib/screens/cards/favourites-first.js";
  import { applyPreset, importPreset, presetMenuItems, restoreFactoryPresets } from "$lib/screens/presets/preset-actions";
  import { presetDialog } from "$lib/screens/presets/preset-dialog.svelte";
  import { Button, CardGrid, CardTile, ContextMenu, EmptyState, Panel } from "$lib/ui";

  const ordered = $derived(favouritesFirst(presets.entries, (entry) => preferences.isFavoritePreset(entry.id)));

  function hintFor(entry: PresetEntry): string | null {
    return entry.kind === "user" ? t("presets.user_hint") : presetHint(entry.id);
  }
</script>

<div class="tab">
  <div class="toolbar">
    <Button icon="plus" onclick={() => presetDialog.openSave()}>{t("home.presets.save_tile")}</Button>
    <Button icon="import" variant="soft" hue="neutral" onclick={() => void importPreset()}>{t("presets.import")}</Button>
    <Button icon="refresh" variant="soft" hue="neutral" onclick={() => void restoreFactoryPresets()}>
      {t("presets.restore_factory")}
    </Button>
  </div>

  {#if presets.entries.length === 0}
    <Panel padding="lg">
      <EmptyState icon="save" hue="blue" title={t("settings.presets.empty_title")} description={t("settings.presets.empty_hint")} />
    </Panel>
  {:else}
    <CardGrid items={ordered} label={t("home.presets.title")}>
      {#snippet item(entry)}
        {@const look = presetLook(entry)}
        {@const favorite = preferences.isFavoritePreset(entry.id)}
        <ContextMenu items={presetMenuItems(entry)} label={look.name}>
          <CardTile
            name={look.name}
            icon={look.icon}
            hue={look.hue}
            hint={hintFor(entry)}
            active={chain.preset === entry.id}
            modifiedLabel={chain.preset === entry.id && chain.presetModified ? t("presets.modified") : undefined}
            {favorite}
            favoriteLabel={t(favorite ? "cards.favorite_remove" : "cards.favorite_add", { name: look.name })}
            onToggleFavorite={() => preferences.toggleFavoritePreset(entry.id)}
            menuLabel={t("cards.more", { name: look.name })}
            onclick={() => void applyPreset(entry)}
          />
        </ContextMenu>
      {/snippet}
    </CardGrid>
  {/if}
</div>

<style>
  .tab {
    display: grid;
    gap: var(--s-4);
  }

  .toolbar {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s-3);
  }
</style>
