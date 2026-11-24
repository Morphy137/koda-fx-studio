<script lang="ts">
  // The control that fits a parameter's kind, for the Advanced sections: a small knob for a
  // float, a switch for a bool, a selector for a choice. Nothing else is needed to reach any
  // parameter.
  import { tick } from "svelte";
  import { chain, isBool, isChoice, optionLabel, paramLabel, type ParamDescriptor } from "$lib/audio";
  import { SegmentedControl, Select, Toggle, type Hue } from "$lib/ui";
  import type { Hue as ControlHue } from "$lib/ui/audio";
  import ParamKnob from "./ParamKnob.svelte";

  interface Props {
    descriptor: ParamDescriptor;
    hue?: ControlHue;
    uiHue?: Hue;
    /**
     * Stretch a choice to the width it is given and fall back from a segmented control to a select
     * when the segment labels do not fit it (primary choices in narrow panels).
     */
    fit?: boolean;
  }

  /** Choices up to this many options fit a segmented control. */
  const MAX_SEGMENTED_OPTIONS = 3;

  let { descriptor, hue = "accent", uiHue = "accent", fit = false }: Props = $props();

  const options = $derived(descriptor.options.map((value) => ({ value, label: optionLabel(descriptor, value) })));
  const choice = $derived(String(chain.values[descriptor.id] ?? descriptor.default));

  let field = $state<HTMLElement>();
  /** Natural width of the segmented control in px; 0 while unknown (it is drawn to be measured). */
  let neededWidth = $state(0);
  let availableWidth = $state(Number.POSITIVE_INFINITY);
  const segmented = $derived(
    options.length <= MAX_SEGMENTED_OPTIONS && (!fit || neededWidth === 0 || neededWidth <= availableWidth),
  );

  $effect(() => {
    if (!fit || !field) return;
    const target = field;
    const observer = new ResizeObserver(() => (availableWidth = target.clientWidth));
    observer.observe(target);
    return () => observer.disconnect();
  });

  // New labels (another descriptor or language) need a fresh measurement of the segmented control.
  $effect(() => {
    if (!fit) return;
    void options;
    neededWidth = 0;
    void tick().then(() => {
      const control = field?.querySelector<HTMLElement>(".segmented");
      if (control) neededWidth = Math.ceil(control.getBoundingClientRect().width);
    });
  });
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
  <div bind:this={field} class={["choice", fit && "fit"]}>
    <span class="caption">{paramLabel(descriptor)}</span>
    {#if segmented}
      <SegmentedControl
        class="choice-segmented"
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

  .fit {
    justify-items: stretch;
    min-width: 0;
  }

  /* Measured at its natural width; it only stays when that fits. */
  .fit :global(.choice-segmented) {
    justify-self: start;
    width: max-content;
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
