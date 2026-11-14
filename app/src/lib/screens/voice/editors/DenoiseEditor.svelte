<script lang="ts">
  // Noise suppression: how much of the cleaned signal is blended in, how far noise may be cut,
  // and a ring showing how sure the detector is that someone is speaking.
  import { chain, engine, moduleVisual } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Badge } from "$lib/ui";
  import ParamKnob from "../controls/ParamKnob.svelte";
  import Display from "../displays/Display.svelte";
  import VoiceRing from "../displays/VoiceRing.svelte";
  import { controlHue } from "../modules";
  import KnobRow from "./KnobRow.svelte";
  import { DENOISE } from "./param-ids";

  const MODULE = "denoise";
  const hue = controlHue(moduleVisual(MODULE).hue);

  /** The backend reports the suppressor idle when the sample rate does not suit it. */
  const unavailable = $derived(
    engine.running && chain.moduleEnabled(MODULE) !== false && !(engine.meters?.denoise.active ?? true),
  );
</script>

<div class="denoise">
  <KnobRow>
    <ParamKnob id={DENOISE.mix} size="lg" {hue} />
    <ParamKnob id={DENOISE.reduction} size="lg" {hue} />
  </KnobRow>
  <Display caption={t("audio.meter.voice")} class="activity">
    <div class="ring"><VoiceRing /></div>
    {#if unavailable}
      <Badge hue="warn" icon="warning" size="sm">{t("audio.meter.denoise_inactive")}</Badge>
    {/if}
  </Display>
</div>

<style>
  .denoise {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--s-5) var(--s-6);
  }

  .denoise :global(.activity) {
    justify-items: center;
    min-width: 190px;
    padding-bottom: var(--s-4);
  }

  .ring {
    display: grid;
    place-items: center;
    padding-top: var(--s-1);
  }
</style>
