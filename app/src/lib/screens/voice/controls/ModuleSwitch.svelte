<script lang="ts">
  // The on/off switch of a module. Renders nothing for the gain stages, which have none.
  import { chain, moduleLabel } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Toggle, type Hue } from "$lib/ui";

  interface Props {
    moduleId: string;
    /** "ink" keeps the track dark on a coloured block. */
    hue?: Hue;
    size?: "sm" | "md";
  }

  let { moduleId, hue = "ink", size = "md" }: Props = $props();

  const enabled = $derived(chain.moduleEnabled(moduleId));
</script>

{#if enabled !== null}
  <Toggle
    {hue}
    {size}
    checked={enabled}
    aria-label={t("audio.chain.module_on", { module: moduleLabel(moduleId) })}
    onchange={(checked) => chain.setModuleEnabled(moduleId, checked)}
  />
{/if}
