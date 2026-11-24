<script lang="ts">
  // Quick setup, starting sound: the factory presets as cards. Applying one keeps the room
  // settings measured in the previous step (gate and denoiser) on top of it.
  import { chain, presetEntryLabel, presetHint, presets } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Badge, CardTile } from "$lib/ui";
  import { presetVisual } from "$lib/screens/presets/preset-visuals";
  import Hero from "./Hero.svelte";
  import { noiseSuggestion } from "./flow.js";
  import { firstRun } from "./first-run.svelte";

  const room = $derived(noiseSuggestion(firstRun.state?.noise_floor_db ?? null));

  async function pick(id: string) {
    if (!(await chain.applyPreset(id)) || !room) return;
    for (const [param, value] of Object.entries(room.params)) chain.setParamById(param, value);
  }
</script>

<div class="preset">
  <Hero icon="sliders" hue="green" title={t("setup.preset.title")} body={t("setup.preset.body")}>
    {#if room}<Badge hue="purple" icon="denoise">{t("setup.preset.tuned")}</Badge>{/if}
  </Hero>
  <div class="grid">
    {#each presets.factory as entry (entry.id)}
      {@const visual = presetVisual(entry)}
      <CardTile
        name={presetEntryLabel(entry)}
        icon={visual.icon}
        hue={visual.hue}
        hint={presetHint(entry.id)}
        active={chain.preset === entry.id}
        aria-pressed={chain.preset === entry.id}
        onclick={() => void pick(entry.id)}
      />
    {/each}
  </div>
</div>

<style>
  .preset {
    display: grid;
    gap: var(--s-4);
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(180px, 1fr));
    gap: var(--s-3);
  }
</style>
