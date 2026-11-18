<script lang="ts">
  // The pads of the soundboard in the shared card grid: favourites first, then the rest. A pad can
  // be dragged to another place inside its group (the new order is saved as the library order), and
  // every pad has a context menu. An "add sounds" tile ends the grid.
  import { soundboard } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { CardGrid, CardTile, ContextMenu } from "$lib/ui";
  import { addSoundsFromDialog, padMenuItems } from "./sound-actions";
  import { displayedSounds, padGroup, reorderDisplayed } from "./sound-order";
  import SoundPad from "./SoundPad.svelte";

  const items = $derived(displayedSounds().map((sound) => ({ id: sound.id, group: padGroup(sound.id), sound })));

  function dropMessage(id: string, position: number, total: number): string {
    return t("cards.reorder.moved", { name: soundboard.find(id)?.name ?? id, position, total });
  }
</script>

<CardGrid {items} sortable label={t("soundboard.pad.list")} onreorder={(order) => void reorderDisplayed(order)} {dropMessage}>
  {#snippet item(entry)}
    <ContextMenu items={padMenuItems(entry.sound)} label={entry.sound.name}>
      <SoundPad sound={entry.sound} />
    </ContextMenu>
  {/snippet}
  {#snippet tail()}
    <CardTile quiet icon="plus" name={t("soundboard.add")} onclick={() => void addSoundsFromDialog()} />
  {/snippet}
</CardGrid>
