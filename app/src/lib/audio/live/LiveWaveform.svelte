<script lang="ts">
  // A scrolling waveform lane fed by the visualiser store. It acquires the visualiser while it is
  // mounted and pushes each frame's new buckets straight into the canvas: no per-frame rendering.
  import { onMount } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";
  import { WaveformScope } from "$lib/ui/audio";
  import type { Hue } from "$lib/ui/audio";
  import { engine } from "../engine.svelte";
  import { visual } from "../visual.svelte";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children"> {
    /** Which tap to draw: the microphone after input gain, or what goes to the cable. */
    source: "input" | "output";
    hue?: Hue;
    tone?: "lane" | "sunken";
    /** Amplitude multiplier: speech peaks sit well below full scale. */
    gain?: number;
  }

  let { source, hue = "accent", tone = "lane", gain = 1, ...rest }: Props = $props();

  let scope: ReturnType<typeof WaveformScope> | undefined = $state();

  onMount(() => {
    const release = visual.use();
    const unsubscribe = visual.subscribe((frame) => {
      const { min, max } = frame[source].waveform;
      scope?.pushMany(min, max);
    });
    return () => {
      unsubscribe();
      release();
    };
  });

  // A stopped engine draws a flat lane instead of freezing the last phrase.
  $effect(() => {
    if (!engine.running) scope?.clear();
  });
</script>

<WaveformScope bind:this={scope} {hue} {tone} {gain} active={visual.active} {...rest} />
