<script lang="ts">
  // The "Add effect" panel: every FX module the backend registers (built from the parameter
  // descriptors, so new modules show up by themselves) with icon, name and a one-line description.
  // Modules already in the chain are marked; choosing another adds it with its default values.
  import { chain, moduleDescription, moduleLabel, moduleVisual, type ModuleView } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Badge, Drawer, Icon, hueStyle, motionReduced, press } from "$lib/ui";
  import { fxChainView } from "./fx-chain.svelte";

  interface Props {
    open?: boolean;
  }

  const ICON_SIZE = 24;
  const ADD_ICON_SIZE = 20;

  let { open = $bindable(false) }: Props = $props();

  const inUse = (module: ModuleView) =>
    fxChainView.isShown(module.id) || chain.moduleEnabled(module.id) === true;

  function add(module: ModuleView) {
    fxChainView.add(module);
    open = false;
    // The editor appears once the sheet has closed; bring it (or the selected tile) into view.
    requestAnimationFrame(() => {
      const target =
        document.getElementById("fx-module-editor") ??
        document.getElementById(`fx-module-${module.id}`);
      target?.scrollIntoView({
        block: "nearest",
        behavior: motionReduced() ? "auto" : "smooth",
      });
    });
  }
</script>

<Drawer bind:open title={t("effects.modules.add_title")} closeLabel={t("common.close")} width="440px">
  <p class="intro">{t("effects.modules.add_description")}</p>
  <ul class="list" role="list">
    {#each chain.fxModules as module (module.id)}
      {@const visual = moduleVisual(module.id)}
      {@const used = inUse(module)}
      {@const description = moduleDescription(module.id)}
      <li>
        <button
          type="button"
          class={["row slab", used && "used"]}
          style={hueStyle(visual.hue)}
          aria-disabled={used}
          onclick={() => {
            if (!used) add(module);
          }}
          use:press
        >
          <span class="mark" aria-hidden="true"><Icon name={visual.icon} size={ICON_SIZE} /></span>
          <span class="text">
            <span class="name display">{moduleLabel(module.id)}</span>
            {#if description}<span class="desc">{description}</span>{/if}
          </span>
          {#if used}
            <Badge hue="ink" size="sm">{t("effects.modules.in_use")}</Badge>
          {:else}
            <span class="plus" aria-hidden="true"><Icon name="plus" size={ADD_ICON_SIZE} /></span>
          {/if}
        </button>
      </li>
    {/each}
  </ul>
</Drawer>

<style>
  .intro {
    margin: 0 0 var(--s-4);
    color: var(--ink-soft);
  }

  .list {
    display: grid;
    gap: var(--s-3);
    margin: 0;
    padding: 0 0 var(--lift-3);
    list-style: none;
  }

  .row {
    --lift: var(--lift-2);
    display: flex;
    align-items: center;
    gap: var(--s-3);
    width: 100%;
    min-height: 64px;
    padding: var(--s-2) var(--s-3);
    border-radius: var(--r-lg);
    background: var(--c);
    color: var(--on-c);
    text-align: left;
  }

  .row.used {
    background: var(--surface-2);
    color: var(--ink-soft);
    cursor: default;
    --shade: var(--shadow-color);
  }

  .mark {
    display: grid;
    flex: none;
    place-items: center;
    width: 40px;
    height: 40px;
    border-radius: var(--r-md);
    background: color-mix(in srgb, currentColor 16%, transparent);
  }

  .text {
    display: grid;
    flex: 1;
    gap: var(--s-1);
    min-width: 0;
  }

  .name {
    padding-top: 0.2em;
    font-size: var(--fs-md);
    line-height: 1.15;
  }

  .desc {
    font-size: var(--fs-xs);
    line-height: 1.35;
    opacity: 0.9;
  }

  .plus {
    display: grid;
    flex: none;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: var(--r-pill);
    background: var(--on-c);
    color: var(--c);
  }
</style>
