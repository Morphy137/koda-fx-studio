<script lang="ts">
  // Character voices grid: favourites pinned first (preserving backend order within each group),
  // plus a Custom indicator when manual FX edits cleared the active character.
  import { chain, characterHint, characterLabel, preferences } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Chip, staggerIn, tooltip } from "$lib/ui";
  import CharacterCard from "./CharacterCard.svelte";
  import { characterVisual } from "./character-visuals";

  const headingId = $props.id();

  const orderedCharacters = $derived([
    ...chain.characters.filter((id) => preferences.isFavoriteCharacter(id)),
    ...chain.characters.filter((id) => !preferences.isFavoriteCharacter(id)),
  ]);
</script>

<section aria-labelledby={headingId}>
  <header class="head">
    <h2 id={headingId} class="display">{t("effects.characters.title")}</h2>
    {#if chain.activeCharacter === null && chain.loaded}
      <span use:tooltip={t("effects.characters.custom_hint")}>
        <Chip hue="neutral" icon="sliders">{t("effects.characters.custom")}</Chip>
      </span>
    {/if}
  </header>

  <ul class="grid" role="list">
    {#each orderedCharacters as id, index (id)}
      {@const visual = characterVisual(id)}
      <li use:staggerIn={{ index, step: 25 }}>
        <CharacterCard
          icon={visual.icon}
          hue={visual.hue}
          name={characterLabel(id)}
          hint={characterHint(id)}
          active={chain.activeCharacter === id}
          favorite={preferences.isFavoriteCharacter(id)}
          onclick={() => void chain.applyCharacter(id)}
          onToggleFavorite={() => preferences.toggleFavoriteCharacter(id)}
        />
      </li>
    {/each}
  </ul>
</section>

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
