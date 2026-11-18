<script lang="ts">
  // A knob bound to one backend parameter. Range, unit, default, scale and readout all come from
  // the parameter's descriptor. While a gesture is running the knob shows its own value and
  // ignores values that arrive from outside, so an `audio://params` echo never fights the hand.
  import {
    chain,
    displayRange,
    formatParamValue,
    fromDisplay,
    numberStep,
    numericValue,
    paramLabel,
    toDisplay,
  } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Knob, type Hue } from "$lib/ui/audio";
  import { shortLabel } from "../labels";

  interface Props {
    /** Parameter id, e.g. `compressor.threshold_db`. */
    id: string;
    size?: "sm" | "md" | "lg";
    hue?: Hue;
    /** Accessible name; defaults to the parameter's full label. */
    ariaLabel?: string;
    /** Hide the caption under the dial (the caller labels the knob itself). */
    showLabel?: boolean;
    disabled?: boolean;
  }

  let { id, size = "md", hue = "accent", ariaLabel, showLabel = true, disabled = false }: Props = $props();

  /** Units whose range spans decades and reads best on a logarithmic dial. */
  const LOG_UNITS = ["hz", "ms"];

  const descriptor = $derived(chain.descriptor(id));
  const stored = $derived(
    descriptor ? toDisplay(descriptor, numericValue(chain.values[id], numericValue(descriptor.default, 0))) : 0,
  );
  /** The value under the user's hand, or null when nothing is being adjusted. */
  let held = $state<number | null>(null);
  const shown = $derived(held ?? stored);

  const range = $derived(descriptor ? displayRange(descriptor) : { min: 0, max: 1 });
  const logarithmic = $derived(
    descriptor !== undefined && LOG_UNITS.includes(descriptor.unit) && descriptor.min > 0,
  );
  /** A gain that can go both ways has its arc start at zero. */
  const bipolar = $derived(descriptor !== undefined && descriptor.unit === "db" && descriptor.min < 0 && descriptor.max > 0);
  const resetValue = $derived(descriptor ? toDisplay(descriptor, numericValue(descriptor.default, 0)) : 0);

  function send(displayed: number) {
    if (descriptor) chain.setParam(descriptor, fromDisplay(descriptor, displayed));
  }
</script>

{#if descriptor}
  <Knob
    {size}
    {hue}
    {disabled}
    value={shown}
    min={range.min}
    max={range.max}
    step={logarithmic ? 0 : numberStep(descriptor)}
    scale={logarithmic ? "log" : "linear"}
    {bipolar}
    origin={0}
    defaultValue={resetValue}
    label={showLabel ? shortLabel(descriptor) : undefined}
    ariaLabel={ariaLabel ?? paramLabel(descriptor)}
    editLabel={t("common.type_value")}
    format={(displayed) => formatParamValue(descriptor, fromDisplay(descriptor, displayed))}
    ongesturestart={() => (held = shown)}
    oninput={(displayed) => {
      held = displayed;
      send(displayed);
    }}
    onchange={send}
    ongestureend={() => (held = null)}
  />
{/if}
