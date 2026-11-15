<script lang="ts">
  // The controls of the selected band: its filter type, then frequency, gain and Q as small
  // knobs, and its on/off switch. Gain is dimmed for the filter types that have none.
  import { chain, isChoice, optionLabel } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Select, Toggle, hueStyle } from "$lib/ui";
  import { kindHasGain } from "$lib/ui/audio";
  import ParamKnob from "../controls/ParamKnob.svelte";
  import { bandHue, bandParamId, graphKind } from "./eq-bands";

  interface Props {
    number: number;
  }

  let { number }: Props = $props();

  const hue = $derived(bandHue(number));
  const kindDescriptor = $derived(chain.descriptor(bandParamId(number, "kind")));
  const kind = $derived(String(chain.values[bandParamId(number, "kind")] ?? ""));
  const hasGain = $derived(kindHasGain(graphKind(kind)));
  const enabledDescriptor = $derived(chain.descriptor(bandParamId(number, "enabled")));
  const enabled = $derived(chain.values[bandParamId(number, "enabled")] !== false);
  const kindOptions = $derived(
    kindDescriptor && isChoice(kindDescriptor)
      ? kindDescriptor.options.map((value) => ({
          value,
          label: optionLabel(kindDescriptor, value),
          swatch: `var(--${hue})`,
        }))
      : [],
  );
</script>

<div class={["row", !enabled && "off"]} style={hueStyle(hue)} role="group" aria-label={t("audio.eq.band", { n: number })}>
  <span class="badge display" aria-hidden="true">{number}</span>
  <div class="kind">
    <Select
      hue={hue}
      options={kindOptions}
      value={kind}
      aria-label={t("audio.param.eq.kind")}
      onchange={(value) => kindDescriptor && chain.setParam(kindDescriptor, value)}
    />
  </div>
  <div class="knobs">
    <ParamKnob id={bandParamId(number, "frequency_hz")} size="sm" {hue} />
    <ParamKnob id={bandParamId(number, "gain_db")} size="sm" {hue} disabled={!hasGain} />
    <ParamKnob id={bandParamId(number, "q")} size="sm" {hue} />
  </div>
  {#if enabledDescriptor}
    <Toggle
      size="sm"
      hue={hue}
      checked={enabled}
      aria-label={t("audio.eq.col.enabled")}
      onchange={(checked) => chain.setParam(enabledDescriptor, checked)}
    />
  {/if}
</div>

<style>
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-3) var(--s-5);
    padding: var(--s-3) var(--s-4);
    border-radius: var(--r-lg);
    background: var(--surface-2);
    transition: opacity var(--dur-2) var(--ease-out);
  }

  .off .knobs {
    opacity: 0.55;
  }

  .badge {
    display: grid;
    flex: none;
    place-items: center;
    width: 36px;
    height: 36px;
    padding-top: 0.2em;
    border-radius: 50%;
    background: var(--c);
    color: var(--on-c);
    box-shadow: 0 var(--lift-1) 0 var(--c-deep);
    font-size: var(--fs-lg);
  }

  .kind {
    min-width: 150px;
  }

  .knobs {
    display: flex;
    gap: var(--s-4);
    margin-left: auto;
    transition: opacity var(--dur-2) var(--ease-out);
  }
</style>
