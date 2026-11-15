<script lang="ts">
  // The output loudness bar against the streaming reference.
  import { engine } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { LoudnessBar } from "$lib/ui/audio";

  /** Common reference for streaming and voice chat, in LUFS. */
  const TARGET_LUFS = -16;
</script>

<LoudnessBar
  style="--length: 100%"
  shortTermLufs={engine.shortTermLufs}
  momentaryLufs={engine.momentaryLufs}
  target={TARGET_LUFS}
  shortLabel={t("audio.loudness.short_term")}
  momentaryLabel={t("audio.loudness.momentary")}
  ariaLabel={t("audio.loudness.title")}
/>
