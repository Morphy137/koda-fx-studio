<script lang="ts">
  // Character voices grid: favourites pinned first (preserving backend order within each group).
  // Every voice has a context menu (apply, rename, edit appearance, delete); the overflow menu restores
  // the factory voices; a "save current voice" tile ends the grid.
  import { characterHint, characters, chain, preferences, type CharacterEntry } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { voiceLook } from "$lib/screens/cards/card-appearance";
  import { CardGrid, CardTile, ContextMenu, IconButton, Menu, type MenuItem } from "$lib/ui";
  import { applyCharacter, characterMenuItems, restoreFactoryCharacters } from "./character-actions";
  import { characterDialog } from "./character-dialog.svelte";
  import CharacterNameModal from "./CharacterNameModal.svelte";

  const headingId = $props.id();

  let menuOpen = $state(false);
  let menuButton: HTMLButtonElement | undefined = $state();

  const orderedCharacters = $derived([
    ...characters.entries.filter((entry) => preferences.isFavoriteCharacter(entry.id)),
    ...characters.entries.filter((entry) => !preferences.isFavoriteCharacter(entry.id)),
  ]);
  const overflowItems = $derived<MenuItem[]>([
    {
      id: "restore",
      label: t("effects.characters.restore_factory"),
      icon: "refresh",
      onselect: () => void restoreFactoryCharacters(),
    },
  ]);

  function hintFor(entry: CharacterEntry): string | null {
    return entry.kind === "user" ? t("effects.characters.user_hint") : characterHint(entry.id);
  }
</script>

<section aria-labelledby={headingId}>
  <header class="head">
    <h2 id={headingId} class="display">{t("effects.characters.title")}</h2>
    <span class="spacer"></span>
    <IconButton
      bind:ref={menuButton}
      icon="more-horizontal"
      variant="ghost"
      hue="ink"
      size="sm"
      label={t("effects.characters.more")}
      aria-haspopup="menu"
      aria-expanded={menuOpen}
      onclick={() => (menuOpen = !menuOpen)}
    />
  </header>
  <Menu
    bind:open={menuOpen}
    anchor={menuButton ?? null}
    items={overflowItems}
    label={t("effects.characters.more")}
    placement="bottom-end"
  />

  <CardGrid items={orderedCharacters} label={t("effects.characters.title")}>
    {#snippet item(entry)}
      {@const look = voiceLook(entry)}
      <ContextMenu items={characterMenuItems(entry)} label={look.name}>
        <CardTile
          name={look.name}
          icon={look.icon}
          hue={look.hue}
          hint={hintFor(entry)}
          active={chain.activeCharacter === entry.id}
          modifiedLabel={chain.activeCharacter === entry.id && chain.characterModified
            ? t("effects.characters.modified")
            : undefined}
          favorite={preferences.isFavoriteCharacter(entry.id)}
          favoriteLabel={t(
            preferences.isFavoriteCharacter(entry.id) ? "cards.favorite_remove" : "cards.favorite_add",
            { name: look.name },
          )}
          onToggleFavorite={() => preferences.toggleFavoriteCharacter(entry.id)}
          menuLabel={t("cards.more", { name: look.name })}
          onclick={() => void applyCharacter(entry)}
        />
      </ContextMenu>
    {/snippet}
    {#snippet tail()}
      <CardTile quiet icon="plus" name={t("effects.characters.save_tile")} onclick={() => characterDialog.openSave()} />
    {/snippet}
  </CardGrid>
</section>

<CharacterNameModal />

<style>
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-3);
    margin-bottom: var(--s-3);
  }

  .spacer {
    flex: 1;
  }
</style>
