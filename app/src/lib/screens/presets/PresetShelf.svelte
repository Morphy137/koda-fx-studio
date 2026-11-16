<script lang="ts">
  // The presets as a shelf of compact cards: factory presets, then the user's, then the "save current
  // as…" tile. Every card has a context menu; clicking one applies it, and the tooltip carries the
  // description of a factory preset.
  import { chain, presetHint, presets } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { presetLook } from "$lib/screens/cards/card-appearance";
  import { CardGrid, CardTile, Chip, ContextMenu, IconButton } from "$lib/ui";
  import { applyPreset, importPreset, presetMenuItems } from "./preset-actions";
  import { presetDialog } from "./preset-dialog.svelte";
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

  <CardGrid items={presets.entries} label={t("home.presets.title")}>
    {#snippet item(entry)}
      {@const look = presetLook(entry)}
      <ContextMenu items={presetMenuItems(entry)} label={look.name}>
        <CardTile
          name={look.name}
          icon={look.icon}
          hue={look.hue}
          hint={entry.kind === "factory" ? presetHint(entry.id) : null}
          active={chain.preset === entry.id}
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
    align-items: center;
    gap: var(--s-3);
    margin-bottom: var(--s-3);
  }

  .spacer {
    flex: 1;
  }
</style>
