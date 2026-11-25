<script lang="ts">
  // The presets as a shelf of compact cards: favourites first, then the rest (built-in, then the
  // user's), then the "save current as…" tile. Every card has a context menu; clicking one applies
  // it, and the tooltip carries the description of a factory preset. While the active preset has
  // unsaved edits the header offers Save, Revert and Save as new.
  import { chain, preferences, presetHint, presets, type PresetEntry } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { presetLook } from "$lib/screens/cards/card-appearance";
  import { favouritesFirst } from "$lib/screens/cards/favourites-first.js";
  import { CardGrid, CardTile, Chip, ContextMenu, IconButton, Menu, type MenuItem } from "$lib/ui";
  import { applyPreset, importPreset, presetMenuItems, restoreFactoryPresets } from "./preset-actions";
  import PresetEditControls from "./PresetEditControls.svelte";
  import { presetDialog } from "./preset-dialog.svelte";

  let menuOpen = $state(false);
  let menuButton: HTMLButtonElement | undefined = $state();

  const ordered = $derived(favouritesFirst(presets.entries, (entry) => preferences.isFavoritePreset(entry.id)));
  const overflowItems = $derived<MenuItem[]>([
    { id: "import", label: t("presets.import"), icon: "import", onselect: () => void importPreset() },
    { id: "restore", label: t("presets.restore_factory"), icon: "refresh", onselect: () => void restoreFactoryPresets() },
  ]);

  function hintFor(entry: PresetEntry): string | null {
    if (entry.kind === "user") return t("presets.user_hint");
    return presetHint(entry.id);
  }
</script>

<section class="shelf" data-tour="presets" aria-labelledby="preset-shelf-title">
  <header class="head">
    <h2 id="preset-shelf-title" class="display">{t("home.presets.title")}</h2>
    {#if chain.preset === null && chain.loaded}
      <Chip hue="neutral" icon="sliders">{t("home.presets.custom")}</Chip>
    {/if}
    <div class="actions">
      <PresetEditControls />
      <IconButton
        bind:ref={menuButton}
        icon="more-horizontal"
        variant="soft"
        hue="neutral"
        size="sm"
        label={t("presets.more")}
        aria-haspopup="menu"
        aria-expanded={menuOpen}
        onclick={() => (menuOpen = !menuOpen)}
      />
    </div>
  </header>
  <Menu
    bind:open={menuOpen}
    anchor={menuButton ?? null}
    items={overflowItems}
    label={t("presets.more")}
    placement="bottom-end"
  />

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
    {#snippet tail()}
      <CardTile quiet icon="plus" name={t("home.presets.save_tile")} onclick={() => presetDialog.openSave()} />
    {/snippet}
  </CardGrid>
</section>

<style>
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-3);
    margin-bottom: var(--s-3);
  }

  /* Pinned to the right: the edit buttons appear beside the overflow button without moving the
     title or the "Custom" chip. */
  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    align-items: center;
    gap: var(--s-2);
    margin-left: auto;
  }
</style>
