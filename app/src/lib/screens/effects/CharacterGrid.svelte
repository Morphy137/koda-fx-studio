<script lang="ts">
  // Character voices grid: favourites pinned first (preserving backend order within each group),
  // the user's saved voices (context menu to rename or delete) and a "save current voice" tile.
  // A Custom indicator with a save button shows when manual FX edits cleared the active character.
  import {
    characterEntryLabel,
    characterHint,
    characters,
    chain,
    preferences,
    type CharacterEntry,
  } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import SavePresetTile from "$lib/screens/presets/SavePresetTile.svelte";
  import { Button, Chip, ContextMenu, staggerIn, tooltip } from "$lib/ui";
  import { applyCharacter, characterMenuItems } from "./character-actions";
  import { characterDialog } from "./character-dialog.svelte";
  import CharacterCard from "./CharacterCard.svelte";
  import CharacterNameModal from "./CharacterNameModal.svelte";
  import { characterEntryVisual } from "./character-visuals";

  /** Matches the minimum height of a character card. */
  const TILE_HEIGHT = "148px";

  const headingId = $props.id();

  const orderedCharacters = $derived([
    ...characters.entries.filter((entry) => preferences.isFavoriteCharacter(entry.id)),
    ...characters.entries.filter((entry) => !preferences.isFavoriteCharacter(entry.id)),
  ]);
  const userPositions = $derived(new Map(characters.user.map((entry, index) => [entry.id, index])));

  function hintFor(entry: CharacterEntry): string | null {
    return entry.kind === "user" ? t("effects.characters.user_hint") : characterHint(entry.id);
  }
</script>

<section aria-labelledby={headingId}>
  <header class="head">
    <h2 id={headingId} class="display">{t("effects.characters.title")}</h2>
    {#if chain.activeCharacter === null && chain.loaded}
      <span use:tooltip={t("effects.characters.custom_hint")}>
        <Chip hue="neutral" icon="sliders">{t("effects.characters.custom")}</Chip>
      </span>
      <Button variant="soft" hue="accent" size="sm" icon="save" onclick={() => characterDialog.openSave()}>
        {t("effects.characters.save_custom")}
      </Button>
    {/if}
  </header>

  <ul class="grid" role="list">
    {#each orderedCharacters as entry, index (entry.id)}
      {@const visual = characterEntryVisual(entry, userPositions.get(entry.id) ?? 0)}
      <li use:staggerIn={{ index, step: 25 }}>
        {#snippet card()}
          <CharacterCard
            icon={visual.icon}
            hue={visual.hue}
            name={characterEntryLabel(entry)}
            hint={hintFor(entry)}
            active={chain.activeCharacter === entry.id}
            favorite={preferences.isFavoriteCharacter(entry.id)}
            onclick={() => void applyCharacter(entry)}
            onToggleFavorite={() => preferences.toggleFavoriteCharacter(entry.id)}
          />
        {/snippet}
        {#if entry.kind === "user"}
          <ContextMenu items={characterMenuItems(entry)} label={characterEntryLabel(entry)}>
            {@render card()}
          </ContextMenu>
        {:else}
          {@render card()}
        {/if}
      </li>
    {/each}
    <li use:staggerIn={{ index: orderedCharacters.length, step: 25 }}>
      <SavePresetTile
        label={t("effects.characters.save_tile")}
        style="--tile-height: {TILE_HEIGHT}"
        onclick={() => characterDialog.openSave()}
      />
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

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(196px, 1fr));
    gap: var(--s-4);
    margin: 0;
    padding: 0 0 var(--lift-3);
    list-style: none;
  }

  .grid > li {
    min-width: 0;
  }
</style>
