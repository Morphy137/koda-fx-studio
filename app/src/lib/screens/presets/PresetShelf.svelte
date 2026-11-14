<script lang="ts">
  // The presets as a shelf of cards: factory presets, then the user's (with a context menu), then
  // the "save current as…" tile. Clicking a card applies it.
  import { chain, presetEntryLabel, presetHint, presets, type PresetEntry } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Chip, ContextMenu, IconButton, staggerIn } from "$lib/ui";
  import { applyPreset, importPreset, presetMenuItems } from "./preset-actions";
  import { presetDialog } from "./preset-dialog.svelte";
  import PresetCard from "./PresetCard.svelte";
  import { presetVisual } from "./preset-visuals";
  import SavePresetTile from "./SavePresetTile.svelte";

  const entries = $derived(presets.entries);
  const userPositions = $derived(new Map(presets.user.map((entry, index) => [entry.id, index])));

  function visualFor(entry: PresetEntry) {
    return presetVisual(entry, userPositions.get(entry.id) ?? 0);
  }
</script>

<section class="shelf" aria-labelledby="preset-shelf-title">
  <header class="head">
    <h2 id="preset-shelf-title" class="display">{t("home.presets.title")}</h2>
    {#if chain.preset === null && chain.loaded}
      <Chip hue="neutral" icon="sliders">{t("home.presets.custom")}</Chip>
    {/if}
    <span class="spacer"></span>
    <IconButton
      icon="import"
      label={t("presets.import")}
      variant="ghost"
      hue="neutral"
      size="sm"
      onclick={() => void importPreset()}
    />
  </header>

  <ul class="grid" role="list">
    {#each entries as entry, index (entry.id)}
      {@const visual = visualFor(entry)}
      <li use:staggerIn={{ index }}>
        {#snippet card()}
          <PresetCard
            icon={visual.icon}
            hue={visual.hue}
            name={presetEntryLabel(entry)}
            hint={entry.kind === "factory" ? presetHint(entry.id) : null}
            active={chain.preset === entry.id}
            onclick={() => void applyPreset(entry)}
          />
        {/snippet}
        {#if entry.kind === "user"}
          <ContextMenu items={presetMenuItems(entry)} label={presetEntryLabel(entry)}>
            {@render card()}
          </ContextMenu>
        {:else}
          {@render card()}
        {/if}
      </li>
    {/each}
    <li use:staggerIn={{ index: entries.length }}>
      <SavePresetTile label={t("home.presets.save_tile")} onclick={() => presetDialog.openSave()} />
    </li>
  </ul>
</section>

<style>
  .head {
    display: flex;
    align-items: center;
    gap: var(--s-3);
    margin-bottom: var(--s-3);
  }

  .spacer {
    flex: 1;
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(144px, 1fr));
    gap: var(--s-4);
    margin: 0;
    padding: 0 0 var(--lift-3);
    list-style: none;
  }

  .grid > li {
    min-width: 0;
  }
</style>
