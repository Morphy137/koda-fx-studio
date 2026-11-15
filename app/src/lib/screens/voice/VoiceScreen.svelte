<script lang="ts">
  // Voice, the heart of the app: the signal path as a strip of tiles you can reorder, and under
  // it the editor of the selected module. Presets and latency sit in the header; a hint appears
  // while the engine is stopped. The selected module follows the URL hash (`/voice#compressor`).
  import { page } from "$app/state";
  import { chain, engine } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import PageHeader from "$lib/shell/PageHeader.svelte";
  import { fade, flyIn, staggerIn, tokenMs } from "$lib/ui";
  import LatencyChip from "./displays/LatencyChip.svelte";
  import ModuleEditor from "./ModuleEditor.svelte";
  import PresetPicker from "./PresetPicker.svelte";
  import { selection } from "./selection.svelte";
  import ChainStrip from "./strip/ChainStrip.svelte";
  import StoppedHint from "./StoppedHint.svelte";
  import VoiceSkeleton from "./VoiceSkeleton.svelte";

  const ENTER_DISTANCE_PX = 12;

  // A module id in the hash (a link from Home) selects that module on arrival, before the first
  // render so the screen opens on it, and again whenever the hash changes by navigation.
  selection.adoptHash(page.url.hash);
  $effect(() => selection.adoptHash(page.url.hash));

  /** Parameters and the module order have both arrived. */
  const ready = $derived(chain.loaded && chain.chainOrder.length > 0);
</script>

<div class="voice">
  <PageHeader title={t("nav.voice")} icon="microphone" hue="red">
    {#snippet actions()}
      <LatencyChip />
      <PresetPicker />
    {/snippet}
  </PageHeader>

  {#if ready}
    <div class="strip" use:staggerIn={{ index: 0 }}><ChainStrip /></div>

    {#if !engine.running}
      <div in:flyIn={{ y: -ENTER_DISTANCE_PX }} out:fade={{ duration: tokenMs("--dur-2") }}>
        <StoppedHint />
      </div>
    {/if}

    <div class="stage" use:staggerIn={{ index: 1 }}>
      {#key selection.moduleId}
        <div
          class="editor"
          in:flyIn={{ y: ENTER_DISTANCE_PX, delay: tokenMs("--dur-2") }}
          out:fade={{ duration: tokenMs("--dur-2") }}
        >
          <ModuleEditor moduleId={selection.moduleId} />
        </div>
      {/key}
    </div>
  {:else}
    <VoiceSkeleton />
  {/if}
</div>

<style>
  .voice {
    display: grid;
    gap: var(--s-4);
    min-width: 0;
  }

  .strip {
    min-width: 0;
    margin-bottom: calc(var(--s-3) * -1);
  }

  /* The outgoing and incoming editors share one cell while they cross-fade. */
  .stage {
    display: grid;
    min-width: 0;
  }

  .editor {
    grid-area: 1 / 1;
    min-width: 0;
    padding-bottom: var(--lift-2);
  }
</style>
