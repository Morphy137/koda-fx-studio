<script lang="ts">
  // A compact preset selector for the header: shows the active preset (or "Custom" when none is
  // active), applies a preset on choice and saves the current voice as a new one. While the active
  // preset has unsaved edits it also offers to save them over it or revert.
  import { chain, presets } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { presetDialog } from "$lib/screens/presets/preset-dialog.svelte";
  import PresetEditControls from "$lib/screens/presets/PresetEditControls.svelte";
  import { presetLook } from "$lib/screens/cards/card-appearance";
  import { IconButton, Select } from "$lib/ui";

  const options = $derived(
    presets.entries.map((entry) => {
      const look = presetLook(entry);
      return { value: entry.id, label: look.name, swatch: `var(--${look.hue})` };
    }),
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
  <PresetEditControls compact />
  <IconButton
    icon="plus"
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
