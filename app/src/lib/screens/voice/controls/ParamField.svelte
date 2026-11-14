<script lang="ts">
  // The control that fits a parameter's kind, for the Advanced sections: a small knob for a
  // float, a switch for a bool, a selector for a choice. Nothing else is needed to reach any
  // parameter.
  import { chain, isBool, isChoice, optionLabel, paramLabel, type ParamDescriptor } from "$lib/audio";
  import { SegmentedControl, Select, Toggle, type Hue } from "$lib/ui";
  import type { Hue as ControlHue } from "$lib/ui/audio";
  import ParamKnob from "./ParamKnob.svelte";

  interface Props {
    descriptor: ParamDescriptor;
    hue?: ControlHue;
    uiHue?: Hue;
  }

  /** Choices up to this many options fit a segmented control. */
  const MAX_SEGMENTED_OPTIONS = 3;

  let { descriptor, hue = "accent", uiHue = "accent" }: Props = $props();

  const options = $derived(descriptor.options.map((value) => ({ value, label: optionLabel(descriptor, value) })));
  const choice = $derived(String(chain.values[descriptor.id] ?? descriptor.default));
</script>

{#if isBool(descriptor)}
  <Toggle
    size="sm"
    hue={uiHue}
    label={paramLabel(descriptor)}
    checked={chain.values[descriptor.id] === true}
    onchange={(checked) => chain.setParam(descriptor, checked)}
  />
{:else if isChoice(descriptor)}
  <div class="choice">
    <span class="caption">{paramLabel(descriptor)}</span>
    {#if options.length <= MAX_SEGMENTED_OPTIONS}
      <SegmentedControl
        size="sm"
        hue={uiHue}
        {options}
        value={choice}
        aria-label={paramLabel(descriptor)}
        onchange={(value) => chain.setParam(descriptor, value)}
      />
    {:else}
      <Select
        hue={uiHue}
        {options}
        value={choice}
        aria-label={paramLabel(descriptor)}
        onchange={(value) => chain.setParam(descriptor, value)}
      />
    {/if}
  </div>
{:else}
  <ParamKnob id={descriptor.id} size="sm" {hue} />
{/if}

<style>
  .choice {
    display: grid;
    justify-items: start;
    gap: var(--s-1);
  }

  .caption {
    font-family: var(--font-display);
    font-stretch: var(--display-stretch);
    font-size: var(--fs-xs);
    letter-spacing: var(--display-tracking);
    text-transform: uppercase;
    color: var(--ink-soft);
  }
</style>
