<script lang="ts">
  // All six FX modules in chain order (`fx_pitch` .. `fx_reverb`), displaying a non-blocking hint
  // whenever Master FX is bypassed.
  import { chain } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Callout, staggerIn } from "$lib/ui";
  import FxModuleCard from "./FxModuleCard.svelte";

  const headingId = $props.id();
</script>

<section class="section" aria-labelledby={headingId}>
  <header class="head">
    <h2 id={headingId} class="display">{t("effects.modules.title")}</h2>
    <p class="subtitle">{t("effects.modules.subtitle")}</p>
  </header>

  {#if !chain.fxEnabled}
    <Callout variant="warn" icon="warning">{t("effects.modules.master_bypassed_hint")}</Callout>
  {/if}

  <div class="grid">
    {#each chain.fxModules as module, index (module.id)}
      <div class="cell" use:staggerIn={{ index, step: 35 }}>
        <FxModuleCard {module} masterEnabled={chain.fxEnabled} />
      </div>
    {/each}
  </div>
</section>

<style>
  .section {
    display: grid;
    gap: var(--s-3);
  }

  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--s-2) var(--s-4);
  }

  .subtitle {
    font-size: var(--fs-sm);
    color: var(--ink-soft);
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(380px, 1fr));
    gap: var(--s-4);
    align-items: start;
  }

  .cell {
    min-width: 0;
  }

  @media (max-width: 520px) {
    .grid {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
