<script lang="ts">
  // Character voices grid: favourites pinned first (preserving backend order within each group).
  // Every voice but Clean has a context menu (apply, rename, delete); the overflow menu restores the
  // factory voices; a "save current voice" tile ends the grid.
  import {
    characterEntryLabel,
    characterHint,
    characters,
    chain,
    preferences,
    type CharacterEntry,
  } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { ContextMenu, IconButton, Menu, staggerIn, type MenuItem } from "$lib/ui";
  import { applyCharacter, characterMenuItems, restoreFactoryCharacters } from "./character-actions";
  import { characterDialog } from "./character-dialog.svelte";
  import CharacterCard from "./CharacterCard.svelte";
  import CharacterNameModal from "./CharacterNameModal.svelte";
  import { characterEntryVisual } from "./character-visuals";
  import SaveVoiceTile from "./SaveVoiceTile.svelte";

  const headingId = $props.id();
  const CLEAN_VOICE_ID = "none";

  let menuOpen = $state(false);
  let menuButton: HTMLButtonElement | undefined = $state();

  const orderedCharacters = $derived([
    ...characters.entries.filter((entry) => preferences.isFavoriteCharacter(entry.id)),
    ...characters.entries.filter((entry) => !preferences.isFavoriteCharacter(entry.id)),
  ]);
  const userPositions = $derived(new Map(characters.user.map((entry, index) => [entry.id, index])));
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

  <ul class="grid" role="list">
    {#each orderedCharacters as entry, index (entry.id)}
      {@const visual = characterEntryVisual(entry, userPositions.get(entry.id) ?? 0)}
      <li use:staggerIn={{ index, step: 20 }}>
        {#snippet card()}
          <CharacterCard
            icon={visual.icon}
            hue={visual.hue}
            name={characterEntryLabel(entry)}
            hint={hintFor(entry)}
            active={chain.activeCharacter === entry.id}
            modified={chain.activeCharacter === entry.id && chain.characterModified}
            favorite={preferences.isFavoriteCharacter(entry.id)}
            onclick={() => void applyCharacter(entry)}
            onToggleFavorite={() => preferences.toggleFavoriteCharacter(entry.id)}
          />
        {/snippet}
        {#if entry.id === CLEAN_VOICE_ID}
          {@render card()}
        {:else}
          <ContextMenu items={characterMenuItems(entry)} label={characterEntryLabel(entry)}>
            {@render card()}
          </ContextMenu>
        {/if}
      </li>
    {/each}
    <li use:staggerIn={{ index: orderedCharacters.length, step: 20 }}>
      <SaveVoiceTile label={t("effects.characters.save_tile")} onclick={() => characterDialog.openSave()} />
    </li>
  </ul>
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

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(168px, 1fr));
    gap: var(--s-3);
    margin: 0;
    padding: 0 0 var(--lift-3);
    list-style: none;
  }

  .grid > li {
    min-width: 0;
  }
</style>
