<script lang="ts">
  // The output spectrum with the input behind it, fed by the visualiser store. Holding the bands
  // in `$state.raw` makes a frame cost two array assignments and one canvas kick.
  import { onMount } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";
  import { SpectrumBars, type Hue } from "$lib/ui/audio";
  import { engine } from "../engine.svelte";
  import { visual } from "../visual.svelte";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children"> {
    hue?: Hue;
    compareHue?: Hue;
    variant?: "bars" | "curve";
    axis?: boolean;
    /** Draw the input signal behind the output. */
    showInput?: boolean;
  }

  const BAND_COUNT = 48;
  const SILENT_BANDS: number[] = new Array<number>(BAND_COUNT).fill(-90);

  let { hue = "accent", compareHue = "blue", variant = "bars", axis = false, showInput = true, ...rest }: Props = $props();

  let output = $state.raw<number[]>(SILENT_BANDS);
  let input = $state.raw<number[]>(SILENT_BANDS);

  onMount(() => {
    const release = visual.use();
    const unsubscribe = visual.subscribe((frame) => {
      output = frame.output.spectrum;
      input = frame.input.spectrum;
    });
    return () => {
      unsubscribe();
      release();
    };
  });

  $effect(() => {
    if (engine.running) return;
    output = SILENT_BANDS;
    input = SILENT_BANDS;
  });
</script>

<SpectrumBars
  bands={output}
  compare={showInput ? input : null}
  {variant}
  {hue}
  {compareHue}
  {axis}
  active={visual.active}
  formatHz={(hz) => (hz >= 1000 ? `${hz / 1000}k` : String(hz))}
  {...rest}
/>
