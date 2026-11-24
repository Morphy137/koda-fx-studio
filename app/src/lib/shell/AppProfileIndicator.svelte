<script lang="ts">
  // A subtle title-bar badge while a per-app profile is in effect: which program switched the
  // voice, and to which preset (or that the user took over by hand).
  import { appProfiles, presets } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { presetLook } from "$lib/screens/cards/card-appearance";
  import { Badge, Tooltip } from "$lib/ui";

  const status = $derived(appProfiles.status);
  const presetName = $derived.by(() => {
    const entry = status ? presets.find(status.preset) : undefined;
    return entry ? presetLook(entry).name : (status?.preset ?? "");
  });
  const hint = $derived(
    status
      ? t(status.overridden ? "settings.app_profiles.indicator_overridden" : "settings.app_profiles.indicator", {
          process: status.process,
          preset: presetName,
        })
      : "",
  );
</script>

{#if status}
  <Tooltip text={hint} placement="bottom">
    <Badge size="sm" variant="soft" hue={status.overridden ? "neutral" : "purple"} icon="bolt" aria-label={hint}>
      {status.process}
    </Badge>
  </Tooltip>
{/if}
