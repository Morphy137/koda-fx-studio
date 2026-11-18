<script lang="ts">
  // Saturation: drive and mix knobs, the character as a two-way switch and the waveshaper curve
  // that reshapes with every change. The output trim is in Advanced.
  import { chain, moduleVisual, optionLabel } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { SegmentedControl, type IconName } from "$lib/ui";
  import ParamKnob from "../controls/ParamKnob.svelte";
  import ShaperCurve from "../displays/ShaperCurve.svelte";
  import { controlHue } from "../modules";
  import KnobRow from "./KnobRow.svelte";
  import { SATURATION } from "./param-ids";

  const MODULE = "saturation";
  const CHARACTER_ICONS: Record<string, IconName> = { symmetric: "waveform", asymmetric: "spectrum" };
  const FALLBACK_ICON: IconName = "waveform";

  const uiHue = moduleVisual(MODULE).hue;
  const hue = controlHue(uiHue);

  const descriptor = $derived(chain.descriptor(SATURATION.character));
  const options = $derived(
    (descriptor?.options ?? []).map((value) => ({
      value,
      label: descriptor ? optionLabel(descriptor, value) : value,
      icon: CHARACTER_ICONS[value] ?? FALLBACK_ICON,
    })),
  );
  const character = $derived(String(chain.values[SATURATION.character] ?? descriptor?.default ?? ""));
</script>

<div class="saturation">
  <div class="curve"><ShaperCurve /></div>
  <div class="controls">
    <KnobRow>
      <ParamKnob id={SATURATION.drive} size="lg" {hue} />
      <ParamKnob id={SATURATION.mix} size="lg" {hue} />
    </KnobRow>
    {#if descriptor}
      <SegmentedControl
        hue={uiHue}
        {options}
        value={character}
        aria-label={t("audio.param.saturation.character")}
        onchange={(value) => chain.setParam(descriptor, value)}
      />
    {/if}
  </div>
</div>

<style>
  .saturation {
    display: grid;
    grid-template-columns: minmax(200px, 270px) minmax(0, 1fr);
    align-items: center;
    gap: var(--s-5) var(--s-6);
  }

  .controls {
    display: grid;
    justify-items: start;
    gap: var(--s-5);
  }

  @media (max-width: 760px) {
    .saturation {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
