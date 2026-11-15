<script lang="ts">
  // Effects screen: Master FX and headphone monitoring controls, the Character Voices grid
  // (favourites pinned first), per-module FX controls and Global Shortcut bindings.
  import { chain, characters, engine } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import StoppedHint from "$lib/screens/voice/StoppedHint.svelte";
  import PageHeader from "$lib/shell/PageHeader.svelte";
  import { Skeleton, fade, flyIn, staggerIn, tokenMs } from "$lib/ui";
  import CharacterGrid from "./CharacterGrid.svelte";
  import ControlBar from "./ControlBar.svelte";
  import FxModulesSection from "./FxModulesSection.svelte";
  import ShortcutsSection from "./ShortcutsSection.svelte";

  const ENTER_DISTANCE_PX = 12;

  const ready = $derived(chain.loaded && characters.entries.length > 0);
</script>

<div class="effects">
  <PageHeader title={t("nav.effects")} icon="wand" hue="purple" />

  {#if ready}
    <div use:staggerIn={{ index: 0 }}>
      <ControlBar />
    </div>

    {#if !engine.running}
      <div in:flyIn={{ y: -ENTER_DISTANCE_PX }} out:fade={{ duration: tokenMs("--dur-2") }}>
        <StoppedHint />
      </div>
    {/if}

    <div use:staggerIn={{ index: 1 }}>
      <CharacterGrid />
    </div>

    <div use:staggerIn={{ index: 2 }}>
      <FxModulesSection />
    </div>

    <div use:staggerIn={{ index: 3 }}>
      <ShortcutsSection />
    </div>
  {:else}
    <div class="skeleton" aria-busy="true" aria-label={t("audio.chain.loading")}>
      <Skeleton height="92px" radius="var(--r-xl)" />
      <div class="skeleton-grid">
        {#each { length: 6 } as _, index (index)}
          <Skeleton height="148px" radius="var(--r-xl)" />
        {/each}
      </div>
      <Skeleton height="260px" radius="var(--r-xl)" />
    </div>
  {/if}
</div>

<style>
  .effects {
    display: grid;
    gap: var(--s-5);
    min-width: 0;
  }

  .skeleton {
    display: grid;
    gap: var(--s-5);
  }

  .skeleton-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(196px, 1fr));
    gap: var(--s-4);
  }
</style>
