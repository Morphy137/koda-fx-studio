<script lang="ts">
  // Home, the cockpit: transport and mute, the mic input gauge with its meters, the presets, the
  // live lanes and spectrum, and a compact picture of the voice chain.
  import { t } from "$lib/i18n/index.svelte";
  import PresetShelf from "$lib/screens/presets/PresetShelf.svelte";
  import { staggerIn } from "$lib/ui";
  import ChainOverview from "./ChainOverview.svelte";
  import InputPanel from "./InputPanel.svelte";
  import LivePanel from "./LivePanel.svelte";
  import TransportBlock from "./TransportBlock.svelte";
</script>

<div class="home">
  <h1 class="sr-only">{t("nav.home")}</h1>
  <div class="hero" use:staggerIn={{ index: 0 }}>
    <TransportBlock />
    <InputPanel />
  </div>
  <div use:staggerIn={{ index: 1 }}><PresetShelf /></div>
  <div use:staggerIn={{ index: 2 }}><LivePanel /></div>
  <div use:staggerIn={{ index: 3 }}><ChainOverview /></div>
</div>

<style>
  .home {
    display: grid;
    gap: var(--s-5);
  }

  .hero {
    display: grid;
    /* The transport block takes the width of its single row; the input panel gets the rest. */
    grid-template-columns: auto minmax(0, 1fr);
    gap: var(--s-4);
  }

  /* Below this the side-by-side panels no longer fit the loudness readings, so they stack. */
  @media (max-width: 1100px) {
    .hero {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
