<script lang="ts">
  // Noise suppression: how much of the cleaned signal is blended in, how far noise may be cut,
  // and a ring showing how sure the detector is that someone is speaking.
  import { chain, engine, moduleVisual, optionLabel } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Badge, SegmentedControl } from "$lib/ui";
  import ParamKnob from "../controls/ParamKnob.svelte";
  import Display from "../displays/Display.svelte";
  import VoiceRing from "../displays/VoiceRing.svelte";
  import { controlHue } from "../modules";
  import KnobRow from "./KnobRow.svelte";
  import { DENOISE } from "./param-ids";

  const MODULE = "denoise";
  const uiHue = moduleVisual(MODULE).hue;
  const hue = controlHue(uiHue);

  const STANDARD = "standard";
  const engineDescriptor = $derived(chain.descriptor(DENOISE.engine));
  const engineOptions = $derived(
    (engineDescriptor?.options ?? []).map((value) => ({
      value,
      label: engineDescriptor ? optionLabel(engineDescriptor, value) : value,
    })),
  );
  const selectedEngine = $derived(String(chain.values[DENOISE.engine] ?? engineDescriptor?.default ?? STANDARD));
  /** The model of the high-quality engine loads on demand; a switch completes once it is ready. */
  const modelStatus = $derived(selectedEngine === STANDARD ? null : (engine.meters?.denoise.hq_status ?? null));

  /** The backend reports the suppressor idle when the sample rate does not suit it. */
  const unavailable = $derived(
    engine.running && chain.moduleEnabled(MODULE) !== false && !(engine.meters?.denoise.active ?? true),
  );
</script>

<div class="denoise">
  {#if engineDescriptor}
    <div class="engine">
      <SegmentedControl
        hue={uiHue}
        options={engineOptions}
        value={selectedEngine}
        aria-label={t("audio.param.denoise.engine")}
        onchange={(value) => chain.setParam(engineDescriptor, value)}
      />
      <p class="hint">{t(`audio.denoise_engine_hint.${selectedEngine === STANDARD ? "standard" : "high_quality"}`)}</p>
      {#if modelStatus === "loading" || modelStatus === "idle"}
        <Badge hue="neutral" icon="refresh" size="sm">{t("audio.meter.denoise_loading")}</Badge>
      {:else if modelStatus === "failed"}
        <Badge hue="warn" icon="warning" size="sm">{t("audio.meter.denoise_failed")}</Badge>
      {/if}
    </div>
  {/if}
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

  .engine {
    display: grid;
    flex-basis: 100%;
    justify-items: start;
    gap: var(--s-2);
  }

  .hint {
    margin: 0;
    color: var(--ink-soft);
    font-size: var(--fs-sm);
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
