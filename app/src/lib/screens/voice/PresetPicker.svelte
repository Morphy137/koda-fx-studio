<script lang="ts">
  // A compact preset selector for the header: shows the active preset, or "Custom" once anything
  // was changed by hand, applies a preset on choice and saves the current voice as a new one.
  import { chain, presetEntryLabel, presets } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { presetDialog } from "$lib/screens/presets/preset-dialog.svelte";
  import { presetVisual } from "$lib/screens/presets/preset-visuals";
  import { IconButton, Select } from "$lib/ui";

  const options = $derived(
    presets.entries.map((entry) => ({
      value: entry.id,
      label: presetEntryLabel(entry),
      swatch: `var(--${presetVisual(entry, presets.user.indexOf(entry)).hue})`,
    })),
  );
</script>

<div class="picker">
  <Select
    class="select"
    {options}
    value={chain.preset}
    placeholder={t("home.presets.custom")}
    aria-label={t("audio.chain.preset")}
    onchange={(id) => void presets.apply(id)}
  />
  <IconButton
    icon="save"
    variant="soft"
    label={t("presets.save_title")}
    onclick={() => presetDialog.openSave()}
  />
</div>

<style>
  .picker {
    display: flex;
    align-items: center;
    gap: var(--s-2);
  }

  .picker :global(.select) {
    min-width: 168px;
  }
</style>
