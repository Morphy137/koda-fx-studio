<script lang="ts">
  // A compact picture of the voice chain: one coloured tile per module in chain order, a dot for
  // on/off and a tiny bar for the modules that reduce gain. A tile opens the Voice screen focused
  // on that module.
  import { chain, moduleLabel, moduleVisual, GAIN_REDUCTION_MODULES, type GainReductionModule } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Icon, hueStyle, press, staggerIn } from "$lib/ui";
  import { voiceHref } from "$lib/shell/nav";
  import GainReductionTick from "./GainReductionTick.svelte";

  const ICON_SIZE = 24;
  const ECHO_MODULE = "echo_cancel";
  const INPUT_MODULE = "input_gain";
  const OUTPUT_MODULE = "output_gain";

  const order = $derived([ECHO_MODULE, INPUT_MODULE, ...chain.chainOrder, OUTPUT_MODULE]);

  function reducesGain(moduleId: string): moduleId is GainReductionModule {
    return (GAIN_REDUCTION_MODULES as readonly string[]).includes(moduleId);
  }
</script>

<section aria-labelledby="chain-overview-title">
  <header class="head">
    <h2 id="chain-overview-title" class="display">{t("home.chain.title")}</h2>
  </header>
  <ul class="tiles" role="list">
    {#each order as moduleId, index (moduleId)}
      {@const visual = moduleVisual(moduleId)}
      {@const enabled = chain.moduleEnabled(moduleId) !== false}
      <li use:staggerIn={{ index, step: 30 }}>
        <a
          class={["tile slab", enabled ? "on" : "off"]}
          style={hueStyle(visual.hue)}
          href={voiceHref(moduleId)}
          aria-label={t("home.chain.open", { module: moduleLabel(moduleId) })}
          use:press
        >
          <span class="top">
            <Icon name={visual.icon} size={ICON_SIZE} />
            <span class="dot" aria-hidden="true"></span>
          </span>
          <span class="name display-sm">{t(`home.chain.short.${moduleId}`)}</span>
          {#if reducesGain(moduleId)}
            <GainReductionTick module={moduleId} />
          {:else}
            <span class="tick-space" aria-hidden="true"></span>
          {/if}
        </a>
      </li>
    {/each}
  </ul>
</section>

<style>
  .head {
    margin-bottom: var(--s-3);
  }

  .tiles {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(88px, 1fr));
    gap: var(--s-3);
    margin: 0;
    padding: 0 0 var(--lift-2);
    list-style: none;
  }

  .tile {
    display: grid;
    gap: var(--s-2);
    align-content: space-between;
    min-height: 92px;
    padding: var(--s-3);
    border-radius: var(--r-lg);
    background: var(--c);
    color: var(--on-c);
  }

  /* A module that is switched off turns into its quiet tint. */
  .off {
    --shade: color-mix(in srgb, var(--c) 30%, var(--c-soft));
    background: var(--c-soft);
    color: var(--ink);
  }

  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .dot {
    width: 10px;
    height: 10px;
    border-radius: var(--r-pill);
    background: currentColor;
    transition:
      background-color var(--dur-2) var(--ease-out),
      box-shadow var(--dur-2) var(--ease-out);
  }

  .off .dot {
    background: transparent;
    box-shadow: inset 0 0 0 2px currentColor;
  }

  .name {
    /* Padding above the capitals keeps accents (Ó) clear of the ellipsis box. */
    padding-top: 0.3em;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--fs-sm);
  }

  .tick-space {
    height: 4px;
  }
</style>
