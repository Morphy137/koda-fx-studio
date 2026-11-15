<script lang="ts">
  // The pads of the soundboard, all the same size, with a context menu on each and an "add sounds"
  // tile after the last one.
  import { soundboard } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import SavePresetTile from "$lib/screens/presets/SavePresetTile.svelte";
  import { ContextMenu, staggerIn } from "$lib/ui";
  import { addSoundsFromDialog, padMenuItems } from "./sound-actions";
  import SoundPad from "./SoundPad.svelte";

  const STAGGER_STEP_MS = 25;
  /** Matches the minimum height of a pad. */
  const TILE_HEIGHT = "132px";

  const total = $derived(soundboard.sounds.length);
</script>

<ul class="grid" role="list" aria-label={t("soundboard.pad.list")}>
  {#each soundboard.sounds as sound, index (sound.id)}
    <li use:staggerIn={{ index, step: STAGGER_STEP_MS }}>
      <ContextMenu items={padMenuItems(sound, index, total)} label={sound.name}>
        <SoundPad {sound} />
      </ContextMenu>
    </li>
  {/each}
  <li use:staggerIn={{ index: total, step: STAGGER_STEP_MS }}>
    <SavePresetTile
      label={t("soundboard.add")}
      style="--tile-height: {TILE_HEIGHT}"
      onclick={() => void addSoundsFromDialog()}
    />
  </li>
</ul>

<style>
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(176px, 1fr));
    grid-auto-rows: minmax(132px, auto);
    gap: var(--s-4);
    margin: 0;
    padding: 0 0 var(--lift-3);
    list-style: none;
  }

  .grid > li {
    min-width: 0;
  }
</style>
