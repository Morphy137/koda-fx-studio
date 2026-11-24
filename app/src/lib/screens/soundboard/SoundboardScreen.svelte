<script lang="ts">
  // Soundboard screen: the add and stop-all actions, the mix, the pads (or the empty state), the
  // edit panel and a drop overlay while files are dragged over the window.
  import { engine, errorLabel, soundboard } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import StoppedHint from "$lib/screens/voice/StoppedHint.svelte";
  import PageHeader from "$lib/shell/PageHeader.svelte";
  import { Button, Callout, EmptyState, Icon, Panel, Skeleton, fade, flyIn, staggerIn, tokenMs } from "$lib/ui";
  import { fileDrop, watchFileDrops } from "./file-drop.svelte";
  import MixBar from "./MixBar.svelte";
  import PadGrid from "./PadGrid.svelte";
  import { addSoundPaths, addSoundsFromDialog } from "./sound-actions";
  import SoundEditor from "./SoundEditor.svelte";

  const ENTER_DISTANCE_PX = 12;
  const DROP_ICON_SIZE = 44;
  const SKELETON_PADS = 6;

  const empty = $derived(soundboard.loaded && soundboard.sounds.length === 0);

  $effect(() => watchFileDrops((paths) => void addSoundPaths(paths)));
</script>

<div class="soundboard">
  <PageHeader title={t("nav.soundboard")} icon="pads" hue="yellow">
    {#snippet actions()}
      <Button icon="plus" onclick={() => void addSoundsFromDialog()}>{t("soundboard.add")}</Button>
      <Button
        variant="soft"
        hue="neutral"
        icon="stop"
        disabled={!soundboard.anyPlaying}
        onclick={() => void soundboard.stopAll()}
      >
        {t("soundboard.stop_all")}
      </Button>
    {/snippet}
  </PageHeader>

  <div data-tour="pads" use:staggerIn={{ index: 0 }}>
    <MixBar />
  </div>

  {#if !engine.running}
    <div in:flyIn={{ y: -ENTER_DISTANCE_PX }} out:fade={{ duration: tokenMs("--dur-2") }}>
      <StoppedHint message={t("soundboard.stopped.hint")} />
    </div>
  {/if}

  <div use:staggerIn={{ index: 1 }}>
    {#if soundboard.loadError}
      <Callout variant="danger" icon="error" title={t("soundboard.load_failed")}>
        {errorLabel(soundboard.loadError)}
        <div class="retry">
          <Button size="sm" variant="soft" hue="danger" icon="refresh" onclick={() => void soundboard.refresh()}>
            {t("common.retry")}
          </Button>
        </div>
      </Callout>
    {:else if !soundboard.loaded}
      <div class="skeleton" aria-busy="true" aria-label={t("soundboard.loading")}>
        {#each { length: SKELETON_PADS } as _, index (index)}
          <Skeleton height="var(--card-h)" radius="var(--r-lg)" />
        {/each}
      </div>
    {:else if empty}
      <Panel padding="lg">
        <EmptyState
          icon="pads"
          hue="yellow"
          title={t("soundboard.empty.title")}
          description={t("soundboard.empty.description")}
        >
          {#snippet action()}
            <Button icon="plus" onclick={() => void addSoundsFromDialog()}>{t("soundboard.add")}</Button>
          {/snippet}
        </EmptyState>
      </Panel>
    {:else}
      <PadGrid />
    {/if}
  </div>
</div>

<SoundEditor />

{#if fileDrop.hovering}
  <div class="drop" role="status" transition:fade={{ duration: tokenMs("--dur-2") }}>
    <div class="drop-card">
      <Icon name="import" size={DROP_ICON_SIZE} />
      <p class="display">{t("soundboard.drop.title")}</p>
      <p class="drop-hint">{t("soundboard.drop.hint")}</p>
    </div>
  </div>
{/if}

<style>
  .soundboard {
    display: grid;
    gap: var(--s-5);
    min-width: 0;
  }

  .skeleton {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(var(--card-col), 1fr));
    gap: var(--s-3);
  }

  .retry {
    margin-top: var(--s-2);
  }

  .drop {
    position: fixed;
    inset: 0;
    z-index: 50;
    display: grid;
    place-items: center;
    padding: var(--s-5);
    background: color-mix(in srgb, var(--accent) 38%, transparent);
    pointer-events: none;
  }

  .drop-card {
    display: grid;
    justify-items: center;
    gap: var(--s-2);
    padding: var(--s-6) var(--s-7);
    border-radius: var(--r-xl);
    background: var(--accent);
    color: var(--on-accent);
    box-shadow: var(--shadow-pop);
    text-align: center;
  }

  .drop-card .display {
    font-size: var(--fs-2xl);
  }

  .drop-hint {
    font-size: var(--fs-sm);
    opacity: 0.9;
  }
</style>
