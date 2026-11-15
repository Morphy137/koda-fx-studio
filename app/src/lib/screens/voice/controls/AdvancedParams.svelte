<script lang="ts">
  // The "Advanced" fold of a module: every parameter of the module that the essentials do not
  // already show, generated from the descriptors so none is unreachable. Hidden when there is
  // nothing left to show.
  import { chain } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Collapsible, type Hue } from "$lib/ui";
  import type { Hue as ControlHue } from "$lib/ui/audio";
  import { selection } from "../selection.svelte";
  import ParamField from "./ParamField.svelte";

  interface Props {
    moduleId: string;
    /** Parameter ids the module's own layout already offers. */
    exclude?: string[];
    hue: ControlHue;
    uiHue: Hue;
  }

  let { moduleId, exclude = [], hue, uiHue }: Props = $props();

  const params = $derived(
    (chain.modules.find((module) => module.id === moduleId)?.params ?? []).filter(
      (descriptor) => !exclude.includes(descriptor.id),
    ),
  );
  const open = $derived(selection.advancedOpen[moduleId] ?? false);
</script>

{#if params.length > 0}
  <Collapsible open={open} onchange={(next) => (selection.advancedOpen[moduleId] = next)}>
    {#snippet trigger()}
      <span class="display-sm">{t("voice.advanced")}</span>
    {/snippet}
    <div class="grid">
      {#each params as descriptor (descriptor.id)}
        <ParamField {descriptor} {hue} {uiHue} />
      {/each}
    </div>
  </Collapsible>
{/if}

<style>
  .grid {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    gap: var(--s-4) var(--s-5);
    padding-top: var(--s-2);
  }
</style>
