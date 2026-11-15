<script lang="ts">
  // All eight FX modules in chain order (`fx_autotune` .. `fx_reverb`), displaying a non-blocking
  // hint whenever Master FX is bypassed and a latency note when auto-tune and pitch stack.
  import { chain } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Callout, staggerIn } from "$lib/ui";
  import FxModuleCard from "./FxModuleCard.svelte";

  const headingId = $props.id();
  const AUTOTUNE_MODULE = "fx_autotune";
  const PITCH_MODULE = "fx_pitch";

  /** Both PSOLA-based modules add 40 ms, so with both active the voice is delayed twice. */
  const doubledLatency = $derived(
    chain.fxEnabled &&
      chain.moduleEnabled(AUTOTUNE_MODULE) === true &&
      chain.moduleEnabled(PITCH_MODULE) === true,
  );
</script>

<section class="section" aria-labelledby={headingId}>
  <h2 id={headingId} class="display">{t("effects.modules.title")}</h2>

  {#if !chain.fxEnabled}
    <Callout variant="warn" icon="warning">{t("effects.modules.master_bypassed_hint")}</Callout>
  {/if}

  {#if doubledLatency}
    <Callout variant="warn" icon="warning">{t("effects.modules.latency_warning")}</Callout>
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
